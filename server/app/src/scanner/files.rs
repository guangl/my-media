use crate::db::{Result, invalid, offline};
use crate::library;
use crate::mymedia::v1::ScanRulesRequest;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexSet, RegexSetBuilder};
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::LazyLock;
use tokio::sync::watch;

static SAMPLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|[._ \-\[])(sample|preview|trailer|预告片?|样片)([._ \-\]]|$)").unwrap()
});
pub(super) struct Rules {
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
    pub(super) fn parse(r: &ScanRulesRequest) -> Result<Self> {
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

    fn skip(&self, path: &Path, dir: bool) -> Option<&'static str> {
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
        if SAMPLE.is_match(&name) {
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
        if !matches!(
            ext.as_str(),
            "mkv"
                | "mp4"
                | "m4v"
                | "mov"
                | "avi"
                | "webm"
                | "ts"
                | "m2ts"
                | "mpg"
                | "mpeg"
                | "flv"
                | "wmv"
                | "m2v"
                | "vob"
        ) {
            return Some("非视频");
        }
        None
    }
}

pub(super) struct File {
    pub(super) path: String,
    pub(super) version: String,
    pub(super) bytes: u64,
}

pub fn version(m: &std::fs::Metadata) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    )
}

pub fn same(path: &str, fp: &str) -> bool {
    let Some((version, _)) = fp.rsplit_once(':') else {
        return false;
    };
    current(&File {
        path: path.to_owned(),
        version: version.to_owned(),
        bytes: 0,
    })
}

pub(super) fn current(file: &File) -> bool {
    let p = Path::new(&file.path);
    p.symlink_metadata()
        .is_ok_and(|m| m.is_file() && version(&m) == file.version)
        && p.canonicalize().is_ok_and(|v| v == p)
}

#[derive(Default)]
pub(super) struct Walk {
    pub(super) files: Vec<File>,
    pub(super) skip: Vec<(String, String)>,
}

fn collect(root: &str, rules: &Rules, tx: &watch::Sender<i32>) -> Option<Walk> {
    let base = library::check_root(root)?;
    let mut walk = Walk::default();
    let mut it = walkdir::WalkDir::new(&base)
        .follow_root_links(false)
        .max_open(8)
        .into_iter();
    while let Some(entry) = it.next() {
        if tx.is_closed() {
            return None;
        }
        let entry = entry.ok()?;
        let p = entry.path();
        let rel = p.strip_prefix(&base).ok()?;
        let dir = entry.file_type().is_dir();
        let reason = if entry.file_type().is_symlink() {
            Some("符号链接")
        } else if dir && p.join(".ignore").try_exists().ok()? {
            Some(".ignore 标记")
        } else {
            rules.skip(rel, dir)
        };
        if let Some(reason) = reason {
            if dir {
                it.skip_current_dir()
            }
            if reason != "非视频" {
                walk.skip.push((p.to_str()?.into(), reason.into()))
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let m = entry.metadata().ok()?;
        if m.len() < rules.min {
            walk.skip.push((p.to_str()?.into(), "低于最小大小".into()));
            continue;
        }
        walk.files.push(File {
            path: p.to_str()?.into(),
            version: version(&m),
            bytes: m.len(),
        });
    }
    Some(walk)
}

pub(super) async fn walk(root: &str, r: &ScanRulesRequest, tx: watch::Sender<i32>) -> Result<Walk> {
    let rules = Rules::parse(r)?;
    let path = root.to_owned();
    tokio::task::spawn_blocking(move || collect(&path, &rules, &tx))
        .await
        .map_err(offline)?
        .ok_or_else(|| invalid("目录无法完整读取"))
}
