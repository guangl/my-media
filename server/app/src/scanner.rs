use crate::{
    db::{Result, invalid, offline},
    *,
};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, BigInt, Bool, Text},
};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexSet, RegexSetBuilder};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use tokio::sync::watch;
static SAMPLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|[._ \-\[])(sample|preview|trailer|预告片?|样片)([._ \-\]]|$)").unwrap()
});
static EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?ix)(?:^|[\s._\[\-])(?:s([0-9]{1,3})[ ._-]*e|(?:ep?|第)\s*|(sp|ova|oad)[. _-]*)([0-9]{1,4})(?:[集话話]|\b|_)").unwrap()
});
static NUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^| - |\[)([0-9]{1,3})(?:\]|$| )").unwrap());
static SEASON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:s(?:eason)?\s*|第)([0-9]{1,3})季?$").unwrap());
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[\s.(\[])(19[0-9]{2}|20[0-9]{2})(?:\b|_)").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\s._\-\[]+(?:2160p|1080p|720p|4k|web-dl|bluray|x26[45]|hevc|tmdb[-=]).*$")
        .unwrap()
});
static GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[[^]]+\]\s*").unwrap());

fn identify(path: &Path, root: &Path, kind: &str) -> (String, String, String, String) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut title = GROUP.replace(&stem, "").to_string();
    let mut season = String::new();
    let mut episode = String::new();
    let mut parent = path.parent().filter(|p| *p != root);
    let folder = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    if kind != "movie" {
        if let Some(dir) = parent {
            let name = folder(dir);
            if let Some(c) = SEASON.captures(&name) {
                season = c[1].parse::<u32>().unwrap().to_string();
                parent = dir.parent().filter(|p| *p != root);
            } else if name.eq_ignore_ascii_case("specials") || name == "特别篇" {
                season = "0".into();
                parent = dir.parent().filter(|p| *p != root);
            }
        }
        if let Some(c) = EP.captures(&title) {
            if c.get(2).is_some() {
                season = "0".into()
            } else if let Some(s) = c.get(1) {
                season = s.as_str().parse::<u32>().unwrap().to_string()
            }
            episode = c[3].parse::<u32>().unwrap().to_string();
            title.truncate(c.get(0).unwrap().start());
        } else if let Some(c) = NUM.captures(&title) {
            episode = c[1].parse::<u32>().unwrap().to_string();
            title.truncate(c.get(0).unwrap().start());
        }
        if !episode.is_empty() && season.is_empty() {
            season = "1".into()
        }
        if title.trim().is_empty()
            && let Some(dir) = parent
        {
            title = folder(dir)
        }
    }
    let mut year = String::new();
    if let Some(c) = YEAR.captures(&title)
        && c.get(0).unwrap().start() > 0
    {
        year = c[1].into();
        title.truncate(c.get(0).unwrap().start());
    }
    title = TAG
        .replace(&title, "")
        .trim_matches(['.', ' ', '_', '-', '[', ']'])
        .replace(['.', '_'], " ");
    if title.is_empty() {
        title = stem.into_owned()
    }
    (title, season, episode, year)
}

struct Rules {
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
    fn parse(r: &ScanRulesRequest) -> Result<Self> {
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
#[derive(QueryableByName)]
struct Config {
    #[diesel(sql_type=Text)]
    kind: String,
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Text)]
    rules: String,
    #[diesel(sql_type=BigInt)]
    rules_version: i64,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
}
async fn config(pool: &db::Db, id: &str) -> Result<Config> {
    sql_query("SELECT kind,provider,rules::text,rules_version,roots FROM mymedia.library WHERE id=$1::uuid")
    .bind::<Text,_>(id).get_result(&mut db::connection(pool).await?).await.map_err(|_|invalid("媒体库不存在"))
}
fn settings(cfg: &Config, id: &str) -> Result<ScanRulesRequest> {
    let mut r: ScanRulesRequest = serde_json::from_str(&cfg.rules).map_err(offline)?;
    r.provider = cfg.provider.clone();
    r.library_id = id.into();
    if cfg.rules == "{}" {
        r.watch = true
    }
    Ok(r)
}
#[derive(QueryableByName)]
struct Known {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    path: String,
    #[diesel(sql_type=Text)]
    fingerprint: String,
    #[diesel(sql_type=Bool)]
    missing: bool,
    #[diesel(sql_type=Bool)]
    held: bool,
}
#[derive(QueryableByName)]
struct Short {
    #[diesel(sql_type=Text)]
    path: String,
    #[diesel(sql_type=Text)]
    fingerprint: String,
}
struct File {
    path: String,
    version: String,
    bytes: u64,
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
fn current(file: &File) -> bool {
    let p = Path::new(&file.path);
    p.symlink_metadata()
        .is_ok_and(|m| m.is_file() && version(&m) == file.version)
        && p.canonicalize().is_ok_and(|v| v == p)
}
#[derive(Default)]
struct Walk {
    files: Vec<File>,
    skip: Vec<(String, String)>,
}
fn collect(root: &str, rules: &Rules, tx: &watch::Sender<i32>) -> Option<Walk> {
    let base = jobs::check_root(root)?;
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
static PROBES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
async fn probe(f: &File) -> (String, String, f64) {
    if f.bytes == 0 {
        return ("空文件".into(), String::new(), 0.);
    }
    let _permit = PROBES.acquire().await.unwrap();
    let _child = metrics::Counter::enter(&metrics::CHILDREN);
    metrics::PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut cmd = tokio::process::Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-show_entries",
        "format=duration,format_name:stream=codec_type,codec_name,width,height",
        "-of",
        "json",
        "-i",
        &f.path,
    ])
    .kill_on_drop(true);
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await else {
        return ("探测失败或超时".into(), String::new(), 0.);
    };
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let tracks = v["streams"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let codec = |kind: &str| {
        tracks
            .iter()
            .find(|s| s["codec_type"] == kind)
            .and_then(|s| s["codec_name"].as_str())
            .unwrap_or("")
    };
    let duration = v["format"]["duration"]
        .as_str()
        .and_then(|n| n.parse::<f64>().ok())
        .unwrap_or_default();
    let container = v["format"]["format_name"].as_str().unwrap_or("");
    let issue = if !out.status.success() || container.is_empty() || !out.stderr.is_empty() {
        "容器损坏或文件不完整"
    } else if codec("video").is_empty() {
        "缺少视频轨"
    } else if codec("audio").is_empty() {
        "缺少音频轨"
    } else if !duration.is_finite() || duration <= 0. {
        "时长异常"
    } else {
        ""
    };
    let mut info = format!(
        "{container} · {} / {} · {duration:.1} 秒",
        codec("video"),
        codec("audio")
    );
    if !subtitles_ok(Path::new(&f.path)) {
        info.push_str(" · 外挂字幕异常")
    }
    (issue.into(), info, duration)
}
fn subtitles_ok(path: &Path) -> bool {
    use std::io::Read;
    for ext in ["srt", "ass", "ssa", "vtt"] {
        let p = path.with_extension(ext);
        if !p.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(file) = std::fs::File::open(p) else {
            return false;
        };
        let mut data = vec![];
        if file.take(262144).read_to_end(&mut data).is_err() {
            return false;
        }
        let s = String::from_utf8_lossy(&data);
        if !s.contains(if matches!(ext, "ass" | "ssa") {
            "[Events]"
        } else {
            "-->"
        }) {
            return false;
        }
    }
    true
}
async fn walk(root: &str, r: &ScanRulesRequest, tx: watch::Sender<i32>) -> Result<Walk> {
    let rules = Rules::parse(r)?;
    let path = root.to_owned();
    tokio::task::spawn_blocking(move || collect(&path, &rules, &tx))
        .await
        .map_err(offline)?
        .ok_or_else(|| invalid("目录无法完整读取"))
}
pub async fn rules(pool: &db::Db, mut r: ScanRulesRequest) -> Result<ScanRulesResponse> {
    let cfg = config(pool, &r.library_id).await?;
    let mut reply = ScanRulesResponse::default();
    match r.action.as_str() {
        "get" => {
            r = settings(&cfg, &r.library_id)?;
        }
        "save" => {
            Rules::parse(&r)?;
            metadata::provider(&r.provider)?;
            r.action.clear();
            r.after.clear();
            let mut c = db::connection(pool).await?;
            sql_query("WITH updated AS (UPDATE mymedia.library SET provider=$2,rules=$3::jsonb,rules_version=rules_version+1,dirty_at=now() WHERE id=$1::uuid RETURNING id)
            UPDATE mymedia.catalog SET provider=CASE WHEN external_id='' THEN $2 ELSE provider END,
            refresh_at=CASE WHEN problem='' THEN now() END,claim=NULL,revision=revision+1
            WHERE library_id IN (SELECT id FROM updated) AND NOT removed AND ((external_id='' AND provider<>$2) OR $4)")
                .bind::<Text,_>(&r.library_id).bind::<Text,_>(&r.provider).bind::<Text,_>(serde_json::to_string(&r).map_err(offline)?)
                .bind::<Bool,_>(settings(&cfg,&r.library_id)?.refresh_days!=r.refresh_days).execute(&mut c).await.map_err(offline)?;
        }
        "preview" => {
            let downloading = services::downloads(pool).await?;
            let mut rows = Vec::new();
            for root in cfg.roots {
                let (tx, _rx) = watch::channel(0);
                let w = walk(&root, &r, tx).await?;
                reply.excluded += w.skip.len() as u32;
                rows.extend(w.skip);
                for f in w.files {
                    let reason = if downloading
                        .iter()
                        .any(|p| Path::new(&f.path).starts_with(p))
                    {
                        reply.excluded += 1;
                        "下载中"
                    } else if r.min_seconds > 0 && below(probe(&f).await.2, r.min_seconds) {
                        reply.excluded += 1;
                        "低于最小时长"
                    } else {
                        reply.included += 1;
                        "纳入扫描"
                    };
                    rows.push((f.path, reason.into()));
                }
            }
            rows.sort_unstable();
            for (key, value) in rows.into_iter().filter(|(k, _)| k > &r.after).take(101) {
                if reply.preview.len() == 100 {
                    reply.next = reply.preview.last().unwrap().key.clone();
                    break;
                }
                reply.preview.push(FieldValue {
                    key,
                    value,
                    ..Default::default()
                })
            }
        }
        _ => return Err(invalid("未知规则操作")),
    }
    reply.rules = Some(r).into();
    Ok(reply)
}
fn below(seconds: f64, min: u32) -> bool {
    seconds > 0. && seconds < f64::from(min)
}
pub struct Lease {
    pub id: String,
    pub token: String,
    pub library: String,
}
async fn flush(
    pool: &db::Db,
    l: &Lease,
    root: &str,
    rules_version: i64,
    rows: &mut Vec<Value>,
) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let n=sql_query("WITH valid AS (
        SELECT s.id,l.provider FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
        WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
        AND l.rules_version=$6 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
    )
    INSERT INTO mymedia.catalog AS c(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,refresh_at)
    SELECT $3::uuid,$4,x.path,x.fp,x.title,x.season,x.episode,x.year,x.info,x.problem,v.provider,
        CASE WHEN x.problem='' THEN now() END
    FROM valid v CROSS JOIN jsonb_to_recordset($5::jsonb) AS x(path text,fp text,title text,season text,episode text,year text,info text,problem text)
    ON CONFLICT(library_id,path) DO UPDATE SET fingerprint=excluded.fingerprint,technical=excluded.technical,
        root=excluded.root,problem=excluded.problem,claim=NULL,refresh_at=excluded.refresh_at,
        removed=false,missing_since=NULL,held=false,note='',thumbnail='',revision=c.revision+1")
        .bind::<Text,_>(&l.id).bind::<Text,_>(&l.token).bind::<Text,_>(&l.library).bind::<Text,_>(root)
        .bind::<Text,_>(serde_json::to_string(rows).map_err(offline)?).bind::<BigInt,_>(rules_version)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    if n != rows.len() {
        return Err(invalid("扫描租约或规则已变化"));
    }
    metrics::INGESTED.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
    rows.clear();
    Ok(())
}
async fn reconcile(
    pool: &db::Db,
    l: &Lease,
    cfg: &Config,
    missing: Vec<String>,
    held: bool,
    again: bool,
) -> Result<()> {
    let mass = held || missing.len() >= 5;
    sql_query("WITH valid AS (
        SELECT s.library_id FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
        WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now() AND l.rules_version=$3 FOR UPDATE OF s
    ), gone AS (
        UPDATE mymedia.catalog c SET missing_since=COALESCE(missing_since,now()),held=$5,
          removed=NOT $5 AND missing_since IS NOT NULL AND missing_since<now()-interval '30 seconds',claim=NULL,revision=revision+1
        WHERE library_id IN (SELECT library_id FROM valid) AND id::text=ANY($4) AND NOT removed
          AND (missing_since IS NULL OR held<>$5 OR (NOT held AND missing_since<now()-interval '30 seconds'))
        RETURNING removed
    )
    UPDATE mymedia.library SET dirty_at=LEAST(dirty_at,now()+CASE WHEN $6 THEN interval '5 seconds' ELSE interval '35 seconds' END)
    WHERE id IN(SELECT library_id FROM valid) AND ($6 OR (NOT $5 AND EXISTS(SELECT FROM gone WHERE NOT removed)))")
        .bind::<Text,_>(&l.id).bind::<Text,_>(&l.token).bind::<BigInt,_>(cfg.rules_version)
        .bind::<Array<Text>,_>(missing).bind::<Bool,_>(mass).bind::<Bool,_>(again)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}
pub async fn scan(pool: &db::Db, l: Lease, root: String, tx: watch::Sender<i32>) -> Result<i32> {
    let cfg = config(pool, &l.library).await?;
    let r = settings(&cfg, &l.library)?;
    let w = walk(&root, &r, tx.clone()).await?;
    let mut known=sql_query("SELECT id::text,path,fingerprint,missing_since IS NOT NULL AS missing,held FROM mymedia.catalog WHERE library_id=$1::uuid AND root=$2 AND NOT removed")
        .bind::<Text,_>(&l.library).bind::<Text,_>(&root).load::<Known>(&mut db::connection(pool).await?).await.map_err(offline)?
        .into_iter().map(|k|(k.path.clone(),k)).collect::<HashMap<_,_>>();
    let short = if r.min_seconds > 0 {
        sql_query(
            "SELECT path,fingerprint FROM mymedia.short_file WHERE library_id=$1::uuid AND root=$2",
        )
        .bind::<Text, _>(&l.library)
        .bind::<Text, _>(&root)
        .load::<Short>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .into_iter()
        .map(|k| (k.path, k.fingerprint))
        .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    let total = known.len();
    let mut count = 0;
    let mut rows = vec![];
    let mut changed = vec![];
    for f in w.files {
        if short
            .get(&f.path)
            .is_some_and(|fp| *fp == format!("{}:{}", f.version, r.min_seconds))
        {
            continue;
        }
        if known.get(&f.path).is_some_and(|k| {
            !k.missing && k.fingerprint == format!("{}:{}", f.version, r.min_seconds)
        }) {
            known.remove(&f.path);
            count += 1;
        } else {
            changed.push(f)
        }
    }
    tx.send_replace(count);
    // Two observations across a quiet interval, shared by the whole batch.
    if changed.iter().any(|f| f.bytes != 0) {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let downloading = if changed.is_empty() {
        vec![]
    } else {
        services::downloads(pool)
            .await
            .map_err(|_| invalid("下载器不可用，暂缓检查新文件"))?
    };
    let mut again = false;
    for f in changed {
        if playback::active() {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        if downloading
            .iter()
            .any(|p| Path::new(&f.path).starts_with(p))
        {
            known.remove(&f.path);
            again = true;
            continue;
        }
        if !current(&f) {
            known.remove(&f.path);
            again = true;
            continue;
        }
        let (problem, info, seconds) = probe(&f).await;
        if !current(&f) {
            known.remove(&f.path);
            again = true;
            continue;
        }
        if below(seconds, r.min_seconds) {
            sql_query("INSERT INTO mymedia.short_file(library_id,root,path,fingerprint) VALUES($1::uuid,$2,$3,$4)
              ON CONFLICT(library_id,path) DO UPDATE SET fingerprint=excluded.fingerprint,root=excluded.root")
            .bind::<Text,_>(&l.library).bind::<Text,_>(&root).bind::<Text,_>(&f.path)
            .bind::<Text,_>(format!("{}:{}",f.version,r.min_seconds))
            .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
            continue;
        }
        known.remove(&f.path);
        let (title, season, episode, year) =
            identify(Path::new(&f.path), Path::new(&root), &cfg.kind);
        rows.push(json!({"path":f.path,"fp":format!("{}:{}",f.version,r.min_seconds),"title":title,"season":season,"episode":episode,"year":year,"problem":problem,"info":info}));
        count += 1;
        tx.send_replace(count);
        if rows.len() >= 64 || count == 1 {
            flush(pool, &l, &root, cfg.rules_version, &mut rows).await?
        }
    }
    flush(pool, &l, &root, cfg.rules_version, &mut rows).await?;
    if jobs::check_root(&root).is_none() {
        return Err(invalid("目录已离线"));
    }
    let mut missing = vec![];
    let mut hold = false;
    for (path, k) in known {
        if k.held {
            hold = true
        }
        if Path::new(&path).try_exists().map_err(offline)? {
            // Existing files filtered by a changed rule are hidden, never unlinked.
            if !k.missing {
                hold = true
            }
        }
        missing.push(k.id);
    }
    hold |= !missing.is_empty() && missing.len() * 2 >= total;
    reconcile(pool, &l, &cfg, missing, hold, again).await?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_names() {
        for (path, t, s, e) in [
            ("/m/Show/Specials/第04话.mp4", "Show", "0", "4"),
            ("/m/番剧/特别篇/第05话.mp4", "番剧", "0", "5"),
            ("/m/Show.S02E03.mkv", "Show", "2", "3"),
            ("/m/番剧/Season 2/第03话.mp4", "番剧", "2", "3"),
            ("/m/[组] 动画 - 01 [1080p].mkv", "动画", "1", "1"),
            ("/m/特别 SP01.mkv", "特别", "0", "1"),
        ] {
            let (name, a, b, _) = identify(Path::new(path), Path::new("/m"), "anime");
            assert_eq!((name.as_str(), a.as_str(), b.as_str()), (t, s, e));
        }
        let (title, _, _, year) = identify(
            Path::new("/m/电影 (2021) 1080p.mkv"),
            Path::new("/m"),
            "movie",
        );
        assert_eq!((title, year), ("电影".into(), "2021".into()));
    }
}

pub async fn monitor(system: Arc<System>) {
    use notify::{RecursiveMode, Watcher};
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let (tx, mut rx) = tokio::sync::mpsc::channel::<PathBuf>(4096);
    let overflow = Arc::new(AtomicBool::new(false));
    let flag = overflow.clone();
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(e) if !e.need_rescan() => {
                if !e.kind.is_access() {
                    for path in e.paths {
                        if tx.try_send(path).is_err() {
                            flag.store(true, Relaxed)
                        }
                    }
                }
            }
            _ => flag.store(true, Relaxed),
        })
        .ok();
    let mut watching = HashSet::new();
    let mut pending = HashSet::new();
    let mut interval = tokio::time::interval(Duration::from_secs(2));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let Ok(pool) = system.ready().await else {
            continue;
        };
        let Ok(mut c) = db::connection(pool).await else {
            continue;
        };
        let Ok(roots) = sql_query(
            "SELECT id::text,roots FROM mymedia.library WHERE rules='{}' OR rules->>'watch'='true'",
        )
        .load::<Watched>(&mut c)
        .await
        else {
            continue;
        };
        drop(c);
        let mut events = HashSet::new();
        while events.len() < 4096
            && let Ok(path) = rx.try_recv()
        {
            events.insert(path);
        }
        let all = overflow.swap(false, Relaxed);
        let mut valid = HashSet::new();
        for row in roots {
            for dir in row.roots {
                let p = PathBuf::from(&dir);
                if all || events.iter().any(|v| v.starts_with(&p)) {
                    pending.insert(row.id.clone());
                }
                if !p.is_dir() {
                    continue;
                }
                valid.insert(p.clone());
                if !watching.contains(&p)
                    && jobs::check_root(&dir).is_some()
                    && let Some(w) = &mut watcher
                    && w.watch(&p, RecursiveMode::Recursive).is_ok()
                {
                    watching.insert(p);
                }
            }
        }
        for old in watching.difference(&valid) {
            if let Some(w) = &mut watcher {
                let _ = w.unwatch(old);
            }
        }
        watching.retain(|p| valid.contains(p));
        let Ok(mut c) = db::connection(pool).await else {
            continue;
        };
        if !pending.is_empty() && sql_query("UPDATE mymedia.library SET dirty_at=now()+interval '2 seconds' WHERE id::text=ANY($1)")
            .bind::<Array<Text>,_>(pending.iter().collect::<Vec<_>>()).execute(&mut c).await.is_ok(){pending.clear()}
        let n=sql_query("WITH due AS (
           SELECT id,CASE WHEN dirty_at IS NOT NULL THEN 'event' ELSE 'reconcile' END AS cause FROM mymedia.library
           WHERE dirty_at<=now() OR reconcile_at<=now() FOR UPDATE SKIP LOCKED
         ), added AS (
           INSERT INTO mymedia.scan(library_id,trigger_kind) SELECT id,cause FROM due ON CONFLICT DO NOTHING RETURNING library_id
         ) UPDATE mymedia.library SET dirty_at=NULL,reconcile_at=now()+interval '6 hours' WHERE id IN (SELECT library_id FROM added)").execute(&mut c).await;
        if matches!(n, Ok(1..)) {
            system.wake.notify_one()
        }
    }
}
#[derive(QueryableByName)]
struct Watched {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Array<Text>)]
    roots: Vec<String>,
}
