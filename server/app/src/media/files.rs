use super::{captions::Inventory, file_version, hls, matches_version, video_extension};
use crate::infrastructure::db::{Result, invalid, offline};
use crate::library;
use crate::mymedia::v1::ScanRulesRequest;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use media_format_core::audio;
use regex::{Regex, RegexSet, RegexSetBuilder};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tokio::sync::watch;

static SAMPLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|[._ \-\[])(sample|preview|trailer|预告片?|样片)([._ \-\]]|$)").unwrap()
});
pub(crate) struct Rules {
    folders: HashSet<String>,
    extensions: HashSet<String>,
    globs: GlobSet,
    patterns: RegexSet,
    min: u64,
}

fn lines(s: &str) -> impl Iterator<Item = &str> {
    s.lines().map(str::trim).filter(|s| !s.is_empty())
}

impl Rules {
    pub(crate) fn parse(r: &ScanRulesRequest) -> Result<Self> {
        if r.folders.len() + r.extensions.len() + r.globs.len() + r.patterns.len() > 8192
            || r.refresh_days > 3650
        {
            return Err(invalid("规则过长或刷新间隔超过 3650 天"));
        }
        let mut builder = GlobSetBuilder::new();
        for g in lines(&r.globs) {
            builder.add(
                GlobBuilder::new(g)
                    .case_insensitive(true)
                    .build()
                    .map_err(|_| invalid("无效通配符"))?,
            );
        }
        Ok(Self {
            folders: lines(&r.folders).map(str::to_lowercase).collect(),
            extensions: lines(&r.extensions)
                .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
                .collect(),
            globs: builder.build().map_err(|_| invalid("通配符过于复杂"))?,
            patterns: RegexSetBuilder::new(lines(&r.patterns))
                .size_limit(1024 * 1024)
                .build()
                .map_err(|_| invalid("正则表达式无效或过于复杂"))?,
            min: u64::from(r.min_kib) * 1024,
        })
    }

    fn skip(&self, path: &Path, dir: bool, kind: &str) -> Option<&'static str> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        if name.starts_with('.')
            || matches!(
                name.as_str(),
                "@eadir" | "#recycle" | "$recycle.bin" | "lost+found"
            )
        {
            return Some("系统或隐藏项目");
        }
        if dir
            && (self.folders.contains(&name)
                || self
                    .folders
                    .contains(&path.to_string_lossy().to_lowercase()))
        {
            return Some("排除目录");
        }
        if name.ends_with(".part")
            || name.ends_with(".tmp")
            || name.ends_with(".!qb")
            || name.ends_with(".crdownload")
            || name.contains(".part.")
        {
            return Some("下载中");
        }
        if !library::local_only(kind) && SAMPLE.is_match(&name) {
            return Some("样片或预告");
        }
        if self.globs.is_match(path) || self.patterns.is_match(&path.to_string_lossy()) {
            return Some("匹配自定义规则");
        }
        if dir {
            return None;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if self.extensions.contains(&ext) {
            return Some("排除扩展名");
        }
        let supported = match kind {
            "music" => audio::music(&ext),
            "novel" => matches!(ext.as_str(), "txt" | "epub"),
            "comic" => ext == "cbz",
            _ => video_extension(&ext),
        };
        if !supported {
            return Some("类型不匹配");
        }
        None
    }
}

pub(crate) struct File {
    pub(crate) path: String,
    pub(crate) version: String,
    pub(crate) bytes: u64,
}

// A detached nested mount can expose a readable, empty directory. Only trust
// absence when the nearest surviving directory is on the original device.
pub(crate) fn checked_exists(root: &Path, path: &Path, fingerprint: &str) -> Result<bool> {
    if path.try_exists().map_err(offline)? {
        return Ok(true);
    }
    let Some(device) = fingerprint
        .split_once(':')
        .and_then(|(dev, _)| dev.parse::<u64>().ok())
    else {
        // Legacy rescan markers such as :kind lack a device number.
        return Ok(false);
    };
    for parent in path.ancestors().skip(1).take_while(|p| p.starts_with(root)) {
        match parent.symlink_metadata() {
            Ok(meta) if meta.is_dir() && meta.dev() == device => return Ok(false),
            Ok(_) => break,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(offline(e)),
        }
    }
    Err(invalid("媒体目录所在设备已变化，暂缓确认缺失"))
}

pub(crate) fn current(file: &File) -> bool {
    matches_version(Path::new(&file.path), &file.version)
}

#[derive(Default)]
pub(crate) struct Walk {
    pub(crate) files: Vec<File>,
    pub(crate) imports: Vec<(String, PathBuf, String)>,
    pub(crate) captions: HashMap<String, Inventory>,
    pub(crate) skip: Vec<(String, String)>,
}

pub(crate) fn read_error(path: &Path, kind: ErrorKind) -> String {
    if kind == ErrorKind::PermissionDenied {
        format!("无权读取 {}，请检查媒体目录权限", path.display())
    } else {
        format!("目录无法完整读取 · {}", path.display())
    }
}

fn collect(
    root: &str,
    kind: &str,
    locale: &str,
    rules: &Rules,
    tx: &watch::Sender<(i32, i32)>,
) -> Result<Walk> {
    let incomplete = || invalid("目录无法完整读取");
    let base = library::check_root(root).ok_or_else(incomplete)?;
    let mut walk = Walk::default();
    let mut captions = vec![];
    let mut it = walkdir::WalkDir::new(&base)
        .follow_root_links(false)
        .max_open(8)
        .into_iter();
    while let Some(entry) = it.next() {
        if tx.is_closed() {
            return Err(incomplete());
        }
        let entry = entry.map_err(|e| {
            invalid(&read_error(
                e.path().unwrap_or(&base),
                e.io_error().map_or(ErrorKind::Other, |err| err.kind()),
            ))
        })?;
        let p = entry.path();
        let rel = p.strip_prefix(&base).map_err(|_| incomplete())?;
        let dir = entry.file_type().is_dir();
        let reason = if entry.file_type().is_symlink() {
            Some("符号链接")
        } else if dir
            && p.join(".ignore")
                .try_exists()
                .map_err(|e| invalid(&read_error(p, e.kind())))?
        {
            Some(".ignore 标记")
        } else {
            rules.skip(rel, dir, kind)
        };
        if let Some(reason) = reason {
            if dir {
                it.skip_current_dir()
            }
            if reason == "类型不匹配"
                && entry.file_type().is_file()
                && ((super::captions::supported(p)
                    && entry
                        .metadata()
                        .is_ok_and(|m| (1..=8388608).contains(&m.len())))
                    || (!p.extension().is_some_and(|v| v.eq_ignore_ascii_case("sub"))
                        && super::captions::bitmap(p)))
            {
                captions.push(p.to_owned());
            }
            if reason != "类型不匹配" {
                walk.skip
                    .push((p.to_str().ok_or_else(incomplete)?.into(), reason.into()))
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let m = p
            .symlink_metadata()
            .map_err(|e| invalid(&read_error(p, e.kind())))?;
        if !m.is_file() {
            continue;
        }
        if m.len() < rules.min && !p.to_str().is_some_and(hls::manifest) {
            walk.skip.push((
                p.to_str().ok_or_else(incomplete)?.into(),
                "低于最小大小".into(),
            ));
            continue;
        }
        walk.files.push(File {
            path: p.to_str().ok_or_else(incomplete)?.into(),
            version: file_version(p, &m),
            bytes: m.len(),
        });
    }
    hls::group(&mut walk.files, rules.min);
    if !captions.is_empty() {
        walk.captions = super::captions::index(
            &walk.files,
            captions,
            &mut walk.imports,
            locale,
            library::auto_import_for(root),
        );
    }
    Ok(walk)
}

pub(crate) async fn walk(
    root: &str,
    kind: &str,
    locale: &str,
    r: &ScanRulesRequest,
    tx: watch::Sender<(i32, i32)>,
) -> Result<Walk> {
    let rules = Rules::parse(r)?;
    let path = root.to_owned();
    let kind = kind.to_owned();
    let locale = locale.to_owned();
    tokio::task::spawn_blocking(move || collect(&path, &kind, &locale, &rules, &tx))
        .await
        .map_err(offline)?
}
