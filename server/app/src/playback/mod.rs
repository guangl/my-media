use crate::{
    System, db,
    db::{Result, invalid, offline},
    files::bandwidth::Input,
    metrics,
    mymedia::v1::{Chapter, PlaybackRequest, PlaybackResponse},
    scanner::{self, discs},
    segments::analysis,
    viewing::Data,
};
use axum::{
    body::{Body, Bytes},
    extract::Path,
    http::{Method, header},
    response::IntoResponse,
};
use axum::{extract::Request, http::StatusCode};
use diesel::{
    sql_query,
    sql_types::{Double, Text},
};
use diesel_async::RunQueryDsl;
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    process::Stdio,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};
use std::{fmt::Write, sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    process::Command,
    sync::{Semaphore, SemaphorePermit},
    time::timeout,
};
use tokio_stream::StreamExt;
use tokio_util::io::ReaderStream;

mod apple;
pub(crate) mod downloads;
mod external_audio;
pub(crate) mod live;
pub(crate) mod matroska;
pub(crate) mod menu;
mod recent;
mod subtitles;

struct Session {
    assets: apple::Assets,
    download: bool,
    menu: menu::Menu,
    disc: Option<Arc<discs::Layout>>,
    reader: Option<Input>,
    id: String,
    path: String,
    fp: String,
    mode: String,
    audio: usize,
    companions: Vec<external_audio::Track>,
    companion: Option<usize>,
    subtitles: Vec<String>,
    fonts: Vec<usize>,
    sidecars: Vec<std::path::PathBuf>,
    duration: f64,
    fmp4: bool,
    av1: bool,
    delay_moov: bool,
    vision: Option<u64>,
    points: Vec<f64>,
    clusters: Option<matroska::Clusters>,
    canvas: (u32, u32),
    preview: AtomicU64,
}
impl Session {
    fn input(
        &self,
        cmd: &mut Command,
        time: f64,
        end: f64,
        absolute: bool,
    ) -> Option<matroska::Slice> {
        if let Some(c) = &self.clusters {
            return Some(c.input(cmd, time, end, absolute));
        }
        if absolute {
            cmd.args(["-copyts", "-start_at_zero"]);
        }
        let source = self.reader.as_ref().map(|reader| reader.url.as_str());
        if source.is_some() {
            network(cmd);
        }
        cmd.args(["-ss", &time.to_string(), "-i", source.unwrap_or(&self.path)]);
        None
    }
    fn feed(&self, child: &mut tokio::process::Child, slice: Option<matroska::Slice>) {
        if let Some(slice) = slice {
            let mut pipe = child.stdin.take().unwrap();
            let path = self.path.clone();
            tokio::spawn(async move {
                let mut file = tokio::fs::File::open(path).await?;
                tokio::io::copy(&mut (&mut file).take(slice.header), &mut pipe).await?;
                file.seek(std::io::SeekFrom::Start(slice.offset)).await?;
                let mut reader = BufReader::with_capacity(256 * 1024, file.take(slice.length));
                tokio::io::copy_buf(&mut reader, &mut pipe).await
            });
        }
    }
}
struct Entry {
    transfer: Arc<live::Transfer>,
    client: String,
    buffer: Option<u32>,
    source_bitrate: f64,
    media_bitrate: Option<(Instant, u32)>,
    health: live::Health,
    session: Arc<Session>,
    last: Instant,
}
impl Entry {
    fn activity(&self) -> Instant {
        self.transfer.latest(self.last)
    }
}

static SESSIONS: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Default::default);
static PROBES: Semaphore = Semaphore::const_new(2);
static WAITING: Semaphore = Semaphore::const_new(12);

// Let short bursts share the two probes without holding a database connection.
// Dropping the future on cancellation releases the queue slot and FIFO wait.
async fn acquire_probe<'a>(
    probes: &'a Semaphore,
    waiting: &Semaphore,
    limit: Duration,
) -> Result<SemaphorePermit<'a>> {
    let busy = || connectrpc::ConnectError::unavailable("正在打开其他影片，请稍后再试");
    if let Ok(permit) = probes.try_acquire() {
        return Ok(permit);
    }
    let _slot = waiting.try_acquire().map_err(|_| busy())?;
    timeout(limit, probes.acquire())
        .await
        .map_err(|_| busy())?
        .map_err(|_| busy())
}

// Short, non-accumulating window. A background operation waits only once
// per work unit so continuous seeks cannot starve it.
static INTERACTIVE_UNTIL: LazyLock<Mutex<Instant>> =
    LazyLock::new(|| Mutex::new(Instant::now() - downloads::SMOOTH_FOR));
const INTERACTIVE_WINDOW: Duration = Duration::from_millis(120);

fn prioritize_playback() {
    *INTERACTIVE_UNTIL.lock().unwrap() = Instant::now() + INTERACTIVE_WINDOW;
}

pub(crate) fn interactive_delay() -> Duration {
    INTERACTIVE_UNTIL
        .lock()
        .unwrap()
        .saturating_duration_since(Instant::now())
}

pub(crate) async fn yield_to_playback() {
    let delay = interactive_delay();
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
}

static ENCODERS: Semaphore = Semaphore::const_new(4);
static PREVIEWS: Semaphore = Semaphore::const_new(2);
pub fn active() -> bool {
    SESSIONS
        .lock()
        .unwrap()
        .values()
        .any(|e| e.activity().elapsed().as_secs() < 45)
}
pub(crate) fn touch(id: &str, position: f64, reading: live::Reading) -> Option<String> {
    let mut sessions = SESSIONS.lock().unwrap();
    let entry = sessions
        .values_mut()
        .find(|e| e.session.id == id && !e.session.download)?;
    let now = Instant::now();
    entry.last = now;
    entry.buffer = reading.buffer;
    entry.media_bitrate = reading
        .bitrate
        .filter(|rate| *rate > 0)
        .map(|rate| (now, rate));
    let reason = entry
        .health
        .observe(now, &reading, entry.session.duration - position)?;
    Some(entry.diagnostic_snapshot(reason))
}

// One event per category and live session, including a successful fallback.
// Do not accept paths, decoder messages or other free-form client data.
pub(crate) fn playback_fault(id: &str, code: &str) -> Option<String> {
    let (bit, reason) = match code {
        "buffer" => (256, "预缓冲失败，已切回原始播放地址"),
        "native" => (1, "系统播放器加载或解码失败"),
        "decoder" => (2, "软件解码器初始化失败"),
        "software" => (4, "软件播放器加载或解码失败"),
        "loading" => (16, "软件播放器打开媒体失败"),
        "audioOutput" => (32, "音频输出初始化失败"),
        "videoOutput" => (64, "视频输出初始化失败"),
        "format" => (128, "媒体格式无法识别或不受支持"),
        "stall" => (8, "播放停滞，重试已耗尽"),
        _ => return None,
    };
    let sessions = SESSIONS.lock().unwrap();
    let entry = sessions
        .values()
        .find(|e| e.session.id == id && !e.session.download)?;
    (entry
        .transfer
        .faults
        .fetch_or(bit, std::sync::atomic::Ordering::Relaxed)
        & bit
        == 0)
        .then(|| entry.diagnostic_snapshot(reason))
}

pub fn close(id: &str) -> Option<String> {
    let mut sessions = SESSIONS.lock().unwrap();
    let key = sessions.iter().find(|(_, e)| e.session.id == id)?.0.clone();
    let entry = sessions.remove(&key)?;
    drop(sessions);
    (!entry.session.download).then(|| entry.diagnostics())
}
fn now_valid(path: &str, fp: &str) -> bool {
    scanner::same(path, fp)
        && db::media()
            .canonicalize()
            .is_ok_and(|m| std::path::Path::new(path).starts_with(m))
}
fn number(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|x| x.is_finite())
        .unwrap_or_default()
}
fn process(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    cmd.args(["-v", "error", "-protocol_whitelist", "file,pipe"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd
}
fn network(cmd: &mut Command) {
    scanner::probe::limit_network_input(cmd);
    cmd.env("no_proxy", "127.0.0.1")
        .args(["-protocol_whitelist", "http,tcp"]);
}
fn probe(path: &str) -> Command {
    let mut cmd = process("ffprobe");
    if path.starts_with("http://127.0.0.1:") {
        network(&mut cmd);
    }
    cmd
}
// Cache only the embedded metadata of ordinary files. Session authorization,
// file identity and external tracks are checked afresh on every open.
#[derive(Default)]
struct ProbeCache {
    entries: VecDeque<(String, String, Bytes)>,
}

impl ProbeCache {
    fn get(&self, path: &str, fp: &str) -> Option<Bytes> {
        self.entries
            .iter()
            .find(|(p, f, _)| p == path && f == fp)
            .map(|(_, _, data)| data.clone())
    }

    fn insert(&mut self, path: &str, fp: &str, data: Bytes) {
        // Keep at most 2 MiB of probe output, even for chapter-heavy movies.
        if data.len() > 64 * 1024 {
            return;
        }
        self.entries.retain(|(p, _, _)| p != path);
        if self.entries.len() >= 32 {
            self.entries.pop_front();
        }
        self.entries
            .push_back((path.to_owned(), fp.to_owned(), data));
    }
}

static PROBE_CACHE: LazyLock<Mutex<ProbeCache>> = LazyLock::new(Mutex::default);

fn probe_file(path: &str, version: &str) -> std::path::PathBuf {
    let key = blake3::hash(format!("v1\0{path}\0{version}").as_bytes());
    db::data().join("cache/tracks").join(key.to_hex().as_str())
}

pub(crate) async fn persist_probe(path: &str, version: &str, bytes: &[u8]) {
    if bytes.len() > 256 * 1024 {
        return;
    }
    let dest = probe_file(path, version);
    let Some(dir) = dest.parent() else { return };
    if tokio::fs::create_dir_all(dir).await.is_err() {
        return;
    }
    let Ok(temp) = tempfile::NamedTempFile::new_in(dir) else {
        return;
    };
    if tokio::fs::write(temp.path(), bytes).await.is_ok() {
        let _ = temp.persist(dest);
    }
}

// Upgrade existing libraries gradually. Fresh scans populate the same cache directly.
pub(crate) async fn warm_tracks(system: Arc<System>) {
    if !crate::files::auto::auto_import() {
        return;
    }
    loop {
        tokio::time::sleep(Duration::from_secs(45)).await;
        let Ok(pool) = system.ready().await else {
            continue;
        };
        let Ok(mut conn) = db::connection(pool).await else {
            continue;
        };
        let rows=sql_query("SELECT json_build_array(c.path,c.fingerprint)::text data FROM mymedia.catalog c
      JOIN mymedia.library l ON l.id=c.library_id WHERE NOT l.retired AND l.kind IN ('anime','series','movie','documentary')
      AND NOT c.root=ANY(l.unavailable) AND c.root=ANY(l.roots) AND NOT c.removed AND NOT c.held
      AND c.problem='' AND c.missing_since IS NULL ORDER BY c.added_at DESC").load::<Data>(&mut conn).await;
        drop(conn);
        let Ok(rows) = rows else { continue };
        for row in rows {
            let Ok((path, fp)) = serde_json::from_str::<(String, String)>(&row.data) else {
                continue;
            };
            let Some((version, _)) = fp.rsplit_once(':') else {
                continue;
            };
            if discs::image(&path)
                || tokio::fs::try_exists(probe_file(&path, version))
                    .await
                    .unwrap_or(true)
            {
                continue;
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
            while active() {
                tokio::time::sleep(Duration::from_secs(15)).await
            }
            if scanner::same(&path, &fp)
                && let Ok(bytes) = probe_bytes(&path).await
                && scanner::same(&path, &fp)
            {
                persist_probe(&path, version, &bytes).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}

async fn inspect(path: &str) -> Result<Value> {
    serde_json::from_slice(&probe_bytes(path).await?).map_err(|_| invalid("无法读取轨道"))
}

async fn probe_bytes(path: &str) -> Result<Bytes> {
    if scanner::probe::m2v(path) {
        return scanner::probe::inspect(path)
            .await
            .filter(|out| out.status.success())
            .map(|out| Bytes::from(out.stdout))
            .ok_or_else(|| invalid("无法读取 MPEG 视频"));
    }
    let _guard = metrics::Counter::enter(&metrics::CHILDREN);
    let out=tokio::time::timeout(Duration::from_secs(12),probe(path).args(["-show_entries","format=start_time,duration,bit_rate:stream=codec_type,codec_name,pix_fmt,codec_tag_string,avg_frame_rate,width,height,channels,sample_rate,bit_rate:stream_side_data=side_data_type,dv_profile:stream_tags=language,title:stream_disposition=comment,hearing_impaired:chapter=start_time:chapter_tags=title","-of","json","-i",path]).output()).await;
    if let Ok(Ok(v)) = out
        && v.status.success()
    {
        return Ok(Bytes::from(v.stdout));
    }
    Err(invalid("无法打开视频或探测超时"))
}
// A segment begins on an actual keyframe. No assumed byte/time mapping.
async fn boundaries(
    fp: &str,
    path: &str,
    duration: f64,
    origin: f64,
) -> Result<(Vec<f64>, Option<matroska::Clusters>)> {
    let _guard = metrics::Counter::enter(&metrics::CHILDREN);
    let source = path.to_owned();
    let version = fp.rsplit_once(':').map_or(fp, |v| v.0).to_owned();
    if let Ok(Some(points)) =
        tokio::task::spawn_blocking(move || matroska::lookup(&source, &version, duration, origin))
            .await
    {
        return Ok(points);
    }
    let bad = || invalid("无法读取关键帧索引");
    let mut child = probe(path)
        .args([
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time,flags",
            "-of",
            "csv=p=0",
            "-i",
            path,
        ])
        .spawn()
        .map_err(|_| bad())?;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut points = vec![0.];
    while let Some(line) = lines.next_line().await.map_err(|_| bad())? {
        if let Some((pts, flags)) = line.split_once(',')
            && flags.starts_with('K')
            && let Ok(t) = pts.parse::<f64>().map(|t| t - origin)
            && t >= points.last().unwrap() + 4.
            && t < duration - 0.2
        {
            if points.len() >= 30000 {
                return Err(bad());
            }
            points.push(t);
        }
    }
    if !child.wait().await.map_err(|_| bad())?.success() {
        return Err(bad());
    }
    points.push(duration);
    Ok((points, None))
}
// Prefer the main dialogue mix. File order breaks ties deterministically.
fn primary_audio(streams: &[&Value]) -> usize {
    streams
        .iter()
        .enumerate()
        .max_by_key(|(index, stream)| {
            let flags = &stream["disposition"];
            let title = stream["tags"]["title"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            let auxiliary = [
                "comment",
                "visual_impaired",
                "hearing_impaired",
                "descriptions",
            ]
            .iter()
            .any(|name| flags[*name] == 1)
                || [
                    "commentary",
                    "audio description",
                    "导演评论",
                    "導演評論",
                    "解说",
                    "解說",
                    "口述影像",
                ]
                .iter()
                .any(|label| title.contains(label));
            let language = stream["tags"]["language"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            let chinese = matches!(language.as_str(), "chi" | "zh" | "zho" | "cmn" | "yue");
            (
                !auxiliary,
                flags["default"] == 1,
                chinese,
                flags["original"] == 1,
                number(&stream["channels"]) as u32,
                number(&stream["bit_rate"]) as u64,
                std::cmp::Reverse(*index),
            )
        })
        .map_or(0, |(index, _)| index)
}

pub async fn start(
    pool: &db::Db,
    r: PlaybackRequest,
    client: String,
    av1_hardware: bool,
) -> Result<PlaybackResponse> {
    if !matches!(r.player.as_str(), "mpv" | "apple")
        || r.device.len() > 128
        || r.disc_title.len() > 10
        || !r
            .disc_title
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
        || !matches!(
            r.mode.as_str(),
            "" | "auto" | "direct" | "remux" | "audio" | "compatible"
        )
    {
        return Err(invalid("播放设备或模式无效"));
    }
    if r.mode == "compatible" && (r.player != "apple" || r.download) {
        return Err(invalid("兼容音轨模式仅用于 Apple 在线播放"));
    }
    if r.download {
        yield_to_playback().await;
    } else {
        prioritize_playback();
    }
    let permit = acquire_probe(&PROBES, &WAITING, Duration::from_secs(10)).await?;
    let suffix = if r.disc_title.is_empty() {
        String::new()
    } else {
        format!(":disc:{}", r.disc_title)
    };
    let row=sql_query("SELECT json_build_object('analyze',c.series<>'' AND c.episode<>'' AND l.kind IN ('anime','series','documentary'),'revision',c.revision,'path',c.path,'fp',c.fingerprint,'file',f.id,'key',mymedia.cut_key(c.library_id,c.path,c.manual_cut),
        'cacheMode',cfg.playback_cache_mode,'cacheMiB',cfg.playback_cache_mib,'position',CASE WHEN r.watched THEN 0 ELSE r.position END,'speed',r.speed,'audio',r.audio,'subtitleMode',cfg.subtitle_mode,'completionMode',cfg.completion_mode)::text AS data
        FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
        CROSS JOIN mymedia.settings cfg JOIN mymedia.edition e ON e.media_id=c.id JOIN mymedia.media_file f ON f.edition_id=e.id
        LEFT JOIN mymedia.resume r ON r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)||$2
        WHERE c.id=$1::uuid AND l.kind NOT IN ('music','novel','comic') AND NOT removed AND problem='' AND missing_since IS NULL AND NOT root=ANY(l.unavailable)")
        .bind::<Text,_>(&r.item_id).bind::<Text,_>(&suffix).load::<Data>(&mut db::connection(pool).await?).await.map_err(offline)?
        .pop().ok_or_else(||invalid("条目不可播放"))?;
    let v: Value = serde_json::from_str(&row.data).map_err(offline)?;
    let field = |name: &str| v[name].as_str().unwrap_or_default().to_owned();
    let path = field("path");
    let fp = field("fp");
    if !now_valid(&path, &fp) {
        return Err(invalid("文件已变化，请重新扫描"));
    }
    let title = if discs::image(&path) {
        Some(
            discs::selected_title(&path, r.disc_angle, &r.disc_title)
                .await
                .ok_or_else(|| invalid("无法识别原盘主视频、所选角度或蓝光剪辑边界"))?,
        )
    } else {
        None
    };
    if title.is_none() && !suffix.is_empty() {
        return Err(invalid("仅支持原盘标题"));
    }
    let disc_titles = title
        .as_ref()
        .map(|t| t.alternatives.clone())
        .unwrap_or_default();
    let disc_angles = title.as_ref().map_or(0, |title| title.angles);
    if r.disc_angle > disc_angles {
        return Err(invalid("没有所选原盘角度"));
    }
    let disc = title.map(|t| Arc::new(t.layout));
    let reader = if let Some(layout) = &disc {
        Some(
            Input::optical(&path, layout.clone())
                .await
                .map_err(|_| invalid("无法读取原盘分段"))?,
        )
    } else {
        None
    };
    let source = reader
        .as_ref()
        .map_or(path.as_str(), |input| input.url.as_str());
    let version = fp.rsplit_once(':').map_or(fp.as_str(), |(v, _)| v);
    let cached = if disc.is_none() {
        PROBE_CACHE.lock().unwrap().get(&path, &fp)
    } else {
        None
    };
    let store_probe = disc.is_none() && cached.is_none();
    // Directory walks and the cold container probe are independent on a NAS.
    let file_id = field("file");
    let (raw, companions, mut sidecars) = tokio::join!(
        async {
            match cached {
                Some(data) => Ok(data),
                None if disc.is_none() => {
                    if let Ok(bytes) = tokio::fs::read(probe_file(&path, version)).await
                        && serde_json::from_slice::<Value>(&bytes)
                            .is_ok_and(|v| v["streams"].is_array())
                    {
                        Ok(Bytes::from(bytes))
                    } else {
                        let raw = probe_bytes(source).await?;
                        persist_probe(&path, version, &raw).await;
                        Ok(raw)
                    }
                }
                None => probe_bytes(source).await,
            }
        },
        async {
            if r.download && r.player != "mpv" && r.mode != "auto" {
                Vec::new()
            } else {
                external_audio::discover(&path).await
            }
        },
        downloads::available(&path, &file_id, true),
    );
    let raw = raw?;
    let info: Value = serde_json::from_slice(&raw).map_err(|_| invalid("无法读取轨道"))?;
    let streams = info["streams"]
        .as_array()
        .ok_or_else(|| invalid("没有媒体轨道"))?;
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .ok_or_else(|| invalid("缺少视频"))?;
    let embedded: Vec<_> = streams
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .collect();
    let audio = if r.audio == 0 {
        primary_audio(&embedded)
    } else {
        r.audio as usize
    };
    let raw_mpeg = scanner::probe::m2v(&path);
    let silent = embedded.is_empty()
        && companions.is_empty()
        && audio == 0
        && raw_mpeg
        && info["format"]["format_name"] == "mpegvideo";
    let companion = audio.checked_sub(embedded.len()).filter(|_| !silent);
    let codec = |s: &Value| s["codec_name"].as_str().unwrap_or("").to_owned();
    let selected = match companion {
        Some(i) => companions
            .get(i)
            .ok_or_else(|| invalid("没有所选音轨"))?
            .codec
            .clone(),
        None if silent => String::new(),
        None => codec(embedded[audio]),
    };
    let native = matches!(
        (codec(video).as_str(), video["pix_fmt"].as_str()),
        (
            "h264" | "hevc",
            None | Some("yuv420p" | "yuvj420p" | "nv12")
        ) | ("hevc", Some("yuv420p10le" | "p010le" | "yuv420p12le"))
    );
    let compatible = matches!(selected.as_str(), "aac" | "ac3" | "eac3" | "mp3");
    let direct = matches!(
        std::path::Path::new(&path)
            .extension()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .to_str(),
        Some("mov" | "mp4" | "m4v")
    );
    // An entire AV1 feature can take longer than the session creation timeout.
    // Encode only the requested GOPs online. Downloads still need one complete MP4.
    let stream_av1 = r.player == "apple"
        && !r.download
        && matches!(r.mode.as_str(), "auto" | "compatible")
        && codec(video) == "av1";
    let av1 = stream_av1
        && av1_hardware
        && r.mode == "auto"
        && matches!(video["pix_fmt"].as_str(), Some("yuv420p" | "yuv420p10le"));
    let prepare = !stream_av1
        && r.player == "apple"
        && (r.mode == "compatible"
            || (r.mode == "auto"
                && (!native
                    || (r.download
                        && (!direct
                            || !compatible
                            || !companions.is_empty()
                            || embedded.iter().any(|s| {
                                !matches!(codec(s).as_str(), "aac" | "ac3" | "eac3" | "mp3")
                            }))))));
    let (mode, reason) = match r.mode.as_str() {
        _ if av1 && compatible => ("remux", "保留 AV1 视频和原音轨"),
        _ if av1 => ("audio", "保留 AV1 视频，仅将音轨转换为 AAC"),
        _ if stream_av1 => ("video", "AV1 按需转换为 H.264 和 AAC"),
        _ if prepare => ("direct", "Apple 兼容 MP4 副本"),
        _ if companion.is_some() && r.player == "apple" => {
            if compatible {
                ("remux", "合并外挂音轨，保留原始音视频流")
            } else {
                ("audio", "合并外挂音轨，仅将音轨转换为 AAC")
            }
        }
        "audio" => ("audio", "指定兼容音轨，视频原样复制"),
        "remux" => ("remux", "指定更换封装，音视频原样复制"),
        "direct" => ("direct", "指定原文件直放"),
        _ if r.player == "mpv" => ("direct", "libmpv 在本机解码原文件"),
        _ if !compatible => ("audio", "音频编码不兼容，仅将音轨转换为 AAC"),
        _ if !direct || (!r.download && audio != 0) => ("remux", "容器不兼容，保留原始音视频流"),
        _ => ("direct", "设备支持原容器和编码"),
    };
    if !prepare
        && r.download
        && (mode != "direct" || (r.player == "apple" && (!direct || !compatible)))
    {
        return Err(invalid("此版本无法在设备上离线直放，请选择兼容版本"));
    }
    if !stream_av1 && !prepare && !native && (mode != "direct" || r.player == "apple") {
        return Err(invalid("请使用支持原始视频编码的客户端，服务端不转码视频"));
    }
    let mut duration = number(&info["format"]["duration"]);
    if duration <= 0. && raw_mpeg {
        duration = scanner::probe::elementary_duration(video).unwrap_or_default();
    }
    if mode != "direct"
        && duration > 0.
        && companion.is_none()
        && std::path::Path::new(&path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mkv"))
        && let Some(end) = matroska::playable_end(
            &path,
            streams,
            audio,
            duration,
            number(&info["format"]["start_time"]),
        )
        .await
    {
        duration = end;
    }
    if duration <= 0. {
        return Err(invalid("无有效时长"));
    }
    // Long compatibility conversions have their own admission limit. They
    // must not occupy both probe slots and block unrelated direct playback.
    let index_permit = (!prepare).then_some(permit);
    let mut assets = apple::Assets::default();
    if prepare {
        let (selected, extra) = if silent || r.download {
            (apple::Audio::All, companions.as_slice())
        } else if let Some(index) = companion {
            (apple::Audio::External, &companions[index..=index])
        } else {
            (apple::Audio::Embedded(audio), &companions[..0])
        };
        assets
            .prepare(
                source,
                if native {
                    video["codec_name"].as_str().unwrap_or_default()
                } else {
                    "convert"
                },
                selected,
                extra,
                duration,
            )
            .await?;
    }
    if r.player == "apple" {
        assets
            .captions(
                &mut sidecars,
                (r.download && r.mode == "auto" && disc.is_none())
                    .then_some((source, streams.as_slice())),
            )
            .await;
    }
    let (points, clusters) = if mode == "direct" {
        (vec![], None)
    } else {
        tokio::time::timeout(
            Duration::from_secs(90),
            boundaries(&fp, source, duration, number(&info["format"]["start_time"])),
        )
        .await
        .map_err(|_| invalid("建立索引超时"))??
    };
    if !now_valid(&path, &fp) {
        return Err(invalid("文件版本已变化"));
    }
    drop(index_permit);
    if store_probe {
        PROBE_CACHE.lock().unwrap().insert(&path, &fp, raw);
    }
    let row=sql_query("INSERT INTO mymedia.play_session(file_id,item_id,device,duration,watch_key) SELECT $1::uuid,id,$3,$4,$5||$6 FROM mymedia.catalog WHERE id=$2::uuid AND NOT removed AND mymedia.cut_key(library_id,path,manual_cut)=$5 FOR SHARE RETURNING json_build_array(id,gen_random_uuid())::text AS data")
        .bind::<Text,_>(field("file")).bind::<Text,_>(&r.item_id).bind::<Text,_>(&r.device)
        .bind::<Double,_>(duration).bind::<Text,_>(field("key")).bind::<Text,_>(suffix).get_result::<Data>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let [id, token]: [String; 2] = serde_json::from_str(&row.data).map_err(offline)?;
    let url = format!(
        "/play/{token}/{}",
        if prepare {
            "compatible.mp4"
        } else if mode == "direct" {
            "original"
        } else {
            "index.m3u8"
        }
    );
    let names: Vec<String> = sidecars
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let mut external_audio: Vec<_> = companions.iter().map(|a| a.label.clone()).collect();
    let bundled = if prepare && r.download {
        std::mem::take(&mut external_audio)
    } else {
        Vec::new()
    };
    let session = Session {
        assets,
        download: r.download,
        menu: menu::Menu::default(),
        companions,
        companion,
        disc,
        reader,
        sidecars,
        id: id.clone(),
        path,
        fp,
        mode: mode.into(),
        audio,
        duration,
        fonts: subtitles::font_indices(streams),
        subtitles: streams
            .iter()
            .filter(|s| s["codec_type"] == "subtitle")
            .map(codec)
            .collect(),
        vision: scanner::probe::vision_profile(video),
        fmp4: av1 || codec(video) == "hevc",
        av1,
        delay_moov: mode == "remux" && matches!(selected.as_str(), "ac3" | "eac3"),
        points,
        clusters,
        canvas: (
            number(&video["width"]) as u32,
            number(&video["height"]) as u32,
        ),
        preview: AtomicU64::new(0),
    };
    if v["analyze"] == true
        && let Some(revision) = v["revision"].as_i64()
    {
        let pool = pool.clone();
        let id = r.item_id.clone();
        tokio::spawn(async move {
            if let Ok(mut conn) = db::connection(&pool).await {
                let _ = analysis::queue(&mut conn, &id, revision, true).await;
            }
        });
    }
    let mut store = SESSIONS.lock().unwrap();
    store.retain(|_, e| e.activity().elapsed() < Duration::from_secs(14400));
    if store.len() >= 64 {
        let key = store
            .iter()
            .min_by_key(|(_, e)| e.activity())
            .unwrap()
            .0
            .clone();
        store.remove(&key);
    }
    store.insert(
        token,
        Entry {
            session: Arc::new(session),
            client,
            buffer: None,
            source_bitrate: number(&info["format"]["bit_rate"]),
            media_bitrate: None,
            health: Default::default(),
            transfer: Arc::default(),
            last: Instant::now(),
        },
    );
    let fps = video[if raw_mpeg {
        "r_frame_rate"
    } else {
        "avg_frame_rate"
    }]
    .as_str()
    .and_then(|s| s.split_once('/'))
    .and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))
    .filter(|v| v.is_finite() && *v > 0.)
    .unwrap_or(24.);
    Ok(PlaybackResponse {
        playback_cache_mode: field("cacheMode"),
        playback_cache_mib: v["cacheMiB"].as_u64().unwrap_or(1024) as u32,
        disc_angles,
        disc_titles,
        disc_title: r.disc_title.clone(),
        external_audio,
        completion_mode: field("completionMode"),
        subtitle_mode: field("subtitleMode"),
        subtitle: subtitles::automatic(&field("subtitleMode"), &names, streams),
        sidecars: names,
        session: id,
        url,
        mode: mode.into(),
        reason: if disc_angles > 0 {
            if r.disc_title.is_empty() {
                format!("ISO 主视频 · {reason}")
            } else {
                format!("ISO {} · {reason}", r.disc_title)
            }
        } else {
            reason.into()
        },
        duration,
        position: number(&v["position"]).min(duration),
        speed: v["speed"].as_f64().unwrap_or(1.),
        audio: if silent {
            "no".into()
        } else {
            (audio + 1).to_string()
        },
        fps,
        bitrate: number(&info["format"]["bit_rate"]),
        tracks: streams
            .iter()
            .map(|s| {
                let mut label = format!(
                    "{} · {} {}",
                    s["codec_type"].as_str().unwrap_or(""),
                    codec(s),
                    s["tags"]["language"].as_str().unwrap_or("")
                );
                if matches!(s["codec_type"].as_str(), Some("audio" | "subtitle")) {
                    if let Some(title) =
                        s["tags"]["title"].as_str().filter(|v| !v.trim().is_empty())
                    {
                        if s["codec_type"] == "subtitle"
                            && let Some(tag) = scanner::captions::script_tag(title)
                        {
                            label.push(' ');
                            label.push_str(tag);
                        }
                        label.push_str(" · ");
                        label.extend(title.chars().filter(|c| !c.is_control()).take(128));
                    }
                    for (flag, name) in [
                        ("comment", " · commentary"),
                        ("hearing_impaired", " · hearing impaired"),
                    ] {
                        if s["disposition"][flag] == 1 {
                            label.push_str(name);
                        }
                    }
                    for (key, unit, scale) in [
                        ("channels", "ch", 1.),
                        ("sample_rate", "Hz", 1.),
                        ("bit_rate", "kbps", 1000.),
                    ] {
                        let value = number(&s[key]) / scale;
                        if value > 0. {
                            label.push_str(&format!(" · {value:.0}{unit}"));
                        }
                    }
                }
                label
            })
            .chain(
                bundled
                    .into_iter()
                    .map(|label| format!("audio · aac {label}")),
            )
            .collect(),
        chapters: info["chapters"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|ch| Chapter {
                seconds: number(&ch["start_time"]),
                title: ch["tags"]["title"].as_str().unwrap_or("").into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    })
}

type Http = std::result::Result<axum::response::Response, StatusCode>;
pub async fn deliver(Path((token, resource)): Path<(String, String)>, req: Request) -> Http {
    let (session, transfer) = {
        let mut entries = SESSIONS.lock().unwrap();
        let entry = entries.get_mut(&token).ok_or(StatusCode::NOT_FOUND)?;
        if entry.activity().elapsed() > Duration::from_secs(14400) {
            return Err(StatusCode::GONE);
        }
        entry.last = Instant::now();
        (entry.session.clone(), entry.transfer.clone())
    };
    if !now_valid(&session.path, &session.fp) {
        return Err(StatusCode::GONE);
    }
    let head = req.method() == Method::HEAD;
    if resource == "speed-test" {
        // Share one immutable payload. Probes must not inflate per-movie transfer statistics.
        static PAYLOAD: &[u8] = &[0_u8; 4 * 1024 * 1024];
        let bytes = if head { &[][..] } else { PAYLOAD };
        return Ok((
            [
                (header::CACHE_CONTROL, "private, no-store, no-transform"),
                (header::CONTENT_TYPE, "application/octet-stream"),
                (header::CONTENT_ENCODING, "identity"),
                (header::CONTENT_LENGTH, "4194304"),
            ],
            bytes,
        )
            .into_response());
    }
    let mut download = (session.download && !head).then(downloads::Turn::default);
    if let Some(turn) = &mut download {
        // A download session can issue many separate Range requests.
        turn.wait().await;
    }
    if !head
        && !session.download
        && (resource == "original" || resource.ends_with(".m4s") || resource.ends_with(".ts"))
    {
        prioritize_playback();
    }
    let mut reply = match resource.as_str() {
        _ if let Some(key) = resource.strip_prefix("sidecar-") => {
            downloads::deliver(&session, key, head).await?
        }
        _ if let Some(key) = resource.strip_prefix("sub-") => {
            subtitles::deliver(&session, key, head, req.headers()).await?
        }
        _ if let Some(key) = resource.strip_prefix("audio-") => {
            let track = key
                .parse::<usize>()
                .ok()
                .and_then(|i| session.companions.get(i))
                .ok_or(StatusCode::NOT_FOUND)?;
            if !track.valid() {
                return Err(StatusCode::GONE);
            }
            original(&track.path, &track.fingerprint, None, req).await?
        }
        "compatible.mp4" if let Some((file, tag)) = &session.assets.video => {
            original(file, tag, None, req).await?
        }
        "original" if session.mode == "direct" && session.assets.video.is_none() => {
            original(&session.path, &session.fp, session.disc.as_deref(), req).await?
        }
        "index.m3u8" if !session.points.is_empty() => playlist(&session),
        "init.mp4" if session.fmp4 => segment(session, 0, head, true).await?,
        _ if let Some(index) = resource
            .strip_suffix(if session.fmp4 { ".m4s" } else { ".ts" })
            .and_then(|v| v.parse().ok()) =>
        {
            segment(session, index, head, false).await?
        }
        _ if let Some(time) = resource
            .strip_suffix(".jpg")
            .and_then(|v| v.parse::<u32>().ok()) =>
        {
            preview(session, time).await?
        }
        _ => return Err(StatusCode::NOT_FOUND),
    };
    reply.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, no-store"),
    );
    if !head {
        reply = reply.map(|body| {
            let body = match download {
                Some(turn) => turn.pace(body),
                None => body,
            };
            transfer.track(body)
        });
    }
    Ok(reply)
}

fn range(s: &str, len: u64) -> Option<(u64, u64)> {
    let (a, b) = s.strip_prefix("bytes=")?.split_once('-')?;
    let last = len.checked_sub(1)?;
    if a.is_empty() {
        let suffix = b.parse::<u64>().ok()?;
        return (suffix > 0).then(|| (len.saturating_sub(suffix), last));
    }
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        last
    } else {
        last.min(b.parse().ok()?)
    };
    (start <= end).then_some((start, end))
}
pub(crate) async fn original(
    path: &str,
    fp: &str,
    disc: Option<&discs::Layout>,
    req: Request,
) -> Http {
    let file = path.to_owned();
    let fp = fp.to_owned();
    let layout = disc.cloned();
    // Keep open, stat, seek and first read on a single worker. Native disc
    // readers must await their permit and first bytes on the async runtime.
    let prepared =
        tokio::task::spawn_blocking(move || open_range(&file, &fp, layout.as_ref(), req))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    match prepared {
        PreparedRange::Ready(response) => Ok(response),
        PreparedRange::Native(builder, start, len) => {
            let reader = disc
                .and_then(|layout| layout.native.as_ref())
                .ok_or(StatusCode::GONE)?;
            let body = reader
                .stream(path, start, len)
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            Ok(builder
                .header(header::CONTENT_LENGTH, len)
                .body(body)
                .unwrap())
        }
    }
}

enum PreparedRange {
    Ready(axum::response::Response),
    Native(axum::http::response::Builder, u64, u64),
}

const READ_BLOCK: usize = 128 * 1024;

fn open_range(
    path: &str,
    fp: &str,
    disc: Option<&discs::Layout>,
    req: Request,
) -> std::result::Result<PreparedRange, StatusCode> {
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| StatusCode::GONE)?;
    let m = f.metadata().map_err(|_| StatusCode::GONE)?;
    if !m.is_file() || !fp.starts_with(&format!("{}:", scanner::version(&m))) {
        return Err(StatusCode::GONE);
    }
    let size = disc.map_or(m.len(), |layout| layout.length);
    // Different angles share an image fingerprint but not the response bytes.
    let mut digest = blake3::Hasher::new();
    digest.update(
        fp.split_once(":prepared:")
            .map_or(fp, |(_, hash)| hash)
            .as_bytes(),
    );
    if let Some(layout) = disc {
        for part in &layout.parts {
            if part
                .start
                .checked_add(part.length)
                .is_none_or(|end| end > m.len())
            {
                return Err(StatusCode::GONE);
            }
            digest.update(&part.start.to_le_bytes());
            digest.update(&part.length.to_le_bytes());
        }
    }
    let etag = format!("\"{}\"", digest.finalize().to_hex());
    if let Some(expected) = req.headers().get(header::IF_MATCH)
        && expected != "*"
        && expected != etag.as_str()
    {
        return Err(StatusCode::PRECONDITION_FAILED);
    }
    let mime = match std::path::Path::new(path)
        .extension()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .to_str()
    {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        _ => "application/octet-stream",
    };
    // Only a strong ETag can validate a resume. We do not emit Last-Modified.
    // An obsolete offset may exceed the new size, so check before parsing Range.
    let requested = req.headers().get(header::RANGE).filter(|_| {
        req.headers()
            .get(header::IF_RANGE)
            .is_none_or(|expected| expected == etag.as_str())
    });
    let mut builder = axum::http::Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, etag)
        .header(header::CONTENT_TYPE, mime);
    let (start, len) = if let Some(bytes) = requested {
        let Some((start, end)) = bytes.to_str().ok().and_then(|v| range(v, size)) else {
            return Ok(PreparedRange::Ready(
                (
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                )
                    .into_response(),
            ));
        };
        builder = builder
            .status(206)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
        (start, end - start + 1)
    } else {
        (0, size)
    };
    let body = if req.method() == Method::HEAD || len == 0 {
        Body::empty()
    } else if disc.is_some_and(|layout| layout.native.is_some()) {
        return Ok(PreparedRange::Native(builder, start, len));
    } else {
        let parts = if let Some(layout) = disc {
            layout.range(start, len).ok_or(StatusCode::GONE)?.parts
        } else {
            vec![discs::Extent { start, length: len }]
        };
        f.seek(SeekFrom::Start(parts[0].start))
            .map_err(|_| StatusCode::GONE)?;
        if parts.len() == 1 {
            // Bound the initial read even for open-ended ranges. The rest
            // stays demand-driven: dropping the body cancels further reads.
            let n = len.min(READ_BLOCK as u64);
            let mut first = vec![0; n as usize];
            f.read_exact(&mut first).map_err(|_| StatusCode::GONE)?;
            if n == len {
                Body::from(first)
            } else {
                let rest = tokio::fs::File::from_std(f).take(len - n);
                Body::from_stream(
                    tokio_stream::once(Ok(Bytes::from(first)))
                        .chain(ReaderStream::with_capacity(rest, READ_BLOCK)),
                )
            }
        } else {
            let mut f = tokio::fs::File::from_std(f);
            // Keep one descriptor open for the entire range. Backpressure and
            // cancellation propagate through the bounded pipe on a client seek.
            let (reader, mut writer) = tokio::io::duplex(256 * 1024);
            tokio::spawn(async move {
                for (i, part) in parts.into_iter().enumerate() {
                    if i != 0 {
                        f.seek(std::io::SeekFrom::Start(part.start)).await?;
                    }
                    let mut chunk =
                        BufReader::with_capacity(128 * 1024, (&mut f).take(part.length));
                    if tokio::io::copy_buf(&mut chunk, &mut writer).await? != part.length {
                        break;
                    }
                }
                Ok::<_, std::io::Error>(())
            });
            Body::from_stream(ReaderStream::with_capacity(reader, 128 * 1024))
        }
    };
    Ok(PreparedRange::Ready(
        builder
            .header(header::CONTENT_LENGTH, len)
            .body(body)
            .unwrap(),
    ))
}
fn playlist(s: &Session) -> axum::response::Response {
    let mut body = String::new();
    let (version, map, ext) = if s.fmp4 {
        (7, "#EXT-X-MAP:URI=\"init.mp4\"\n", "m4s")
    } else {
        (3, "", "ts")
    };
    let mut longest = 1;
    for (i, w) in s.points.windows(2).enumerate() {
        let length = w[1] - w[0];
        longest = longest.max(length.ceil() as u32);
        let _ = writeln!(body, "#EXTINF:{length:.6},\n{i}.{ext}");
    }
    ([(header::CONTENT_TYPE,"application/vnd.apple.mpegurl")],format!("#EXTM3U\n#EXT-X-VERSION:{version}\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-TARGETDURATION:{longest}\n{map}{body}#EXT-X-ENDLIST\n")).into_response()
}
// FFmpeg emits ftyp and moov before the fragments. Read only those two boxes
// so the initialization segment is bounded and media data can still stream.
async fn read_init(reader: &mut (impl tokio::io::AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut init = Vec::new();
    for kind in [b"ftyp", b"moov"] {
        let mut header = [0; 8];
        reader.read_exact(&mut header).await?;
        let size = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        if &header[4..] != kind || !(8..=1024 * 1024).contains(&size) {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        init.extend_from_slice(&header);
        let offset = init.len();
        init.resize(offset + size - 8, 0);
        reader.read_exact(&mut init[offset..]).await?;
    }
    Ok(init)
}

// Independent AAC encoders each produce a priming frame and round their
// last frame up. Align both ends to the same absolute AAC clock so seeks
// and out-of-order requests produce exactly adjacent packets.
fn aac_filters(start: f64, end: f64) -> (String, String) {
    let boundary = |seconds: f64| (seconds * 48000. / 1024.).round() as i64 * 1024;
    // first_pts uses input samples. Normalize before aligning 44.1 kHz sources.
    let first = boundary(start);
    let last = boundary(end);
    let samples = last - first;
    (
        format!(
            "aresample=48000,aresample=async=1000:first_pts={first},apad=whole_len={samples},atrim=end_sample={samples}"
        ),
        format!("noise=drop='lt(pts,{first})+gte(pts,{last})'"),
    )
}

async fn segment(s: Arc<Session>, index: usize, head: bool, init: bool) -> Http {
    let pair = s
        .points
        .get(index..)
        .and_then(|v| v.get(..2))
        .ok_or(StatusCode::NOT_FOUND)?;
    let headers = [(
        header::CONTENT_TYPE,
        if s.fmp4 { "video/mp4" } else { "video/mp2t" },
    )];
    if head {
        return Ok((headers, Body::empty()).into_response());
    }
    if let Some(i) = s.companion
        && !s.companions[i].valid()
    {
        return Err(StatusCode::GONE);
    }
    if !init && let Some(bytes) = recent::RECENT.lock().unwrap().get(&s, index) {
        return Ok((headers, bytes).into_response());
    }
    let slot = ENCODERS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let guard = metrics::Counter::enter(&metrics::CHILDREN);
    let start = pair[0];
    // Demuxers can seek one GOP before the requested keyframe. Trim copied
    // packets by presentation time, so adjacent segments never replay a GOP.
    let trim = format!(
        "noise=drop='lt(pts*tb,{})+gte(pts*tb,{})'",
        start - 0.00001,
        pair[1] - 0.00001
    );
    // Keep each HEVC GOP together in decode order. Leading B-frames can
    // precede their keyframe in presentation time but depend on that frame.
    // With delayed moov FFmpeg sees the first packet and accounts for the
    // composition offset itself. Applying setts again shifts video early.
    let video_filter = if s.fmp4 && !s.av1 {
        let mut filter = format!(
            "noise=drop='if(key,st(0,between(pts*tb,{},{})));not(ld(0))'",
            start - 0.00001,
            pair[1] - 0.00001
        );
        if !s.delay_moov {
            filter.push_str(",setts=pts=PTS-STARTPTS+STARTDTS:dts=DTS-STARTPTS+STARTDTS");
        }
        filter
    } else {
        trim.clone()
    };
    let mut cmd = process("ffmpeg");
    let video = s.mode == "video";
    if video {
        cmd.args(["-threads", "4"]);
    }
    let slice = s.input(&mut cmd, start, pair[1], true);
    let mapping = if let Some(index) = s.companion {
        let track = &s.companions[index];
        cmd.args(["-ss", &start.to_string(), "-i", &track.path]);
        "1:a:0".to_owned()
    } else {
        format!("0:a:{}", s.audio)
    };
    cmd.args([
        "-to",
        &pair[1].to_string(),
        // Chapter metadata is returned by the RPC. MP4 muxers otherwise
        // synthesize an extra text track that breaks AVPlayer HLS.
        "-map_chapters",
        "-1",
        "-map",
        "0:v:0",
        "-map",
        &mapping,
        "-c:v",
        if video { "libx264" } else { "copy" },
        "-c:a",
        if video || s.mode == "audio" {
            "aac"
        } else {
            "copy"
        },
    ]);
    if video {
        // Cluster reads include a preceding GOP. Trim before encoding so every
        // independently fetched TS starts with a fresh IDR on the shared clock.
        cmd.args([
            "-vf",
            &format!(
                "trim=start={start}:end={},pad=ceil(iw/2)*2:ceil(ih/2)*2",
                pair[1]
            ),
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-threads:v",
            "4",
            "-pix_fmt",
            "yuv420p",
            "-fps_mode",
            "passthrough",
            "-enc_time_base:v",
            "1:90000",
        ]);
    } else {
        // Filtering encoded packets a second time can discard the first IDR
        // when the encoder rounds its timestamp below the segment boundary.
        cmd.args(["-bsf:v", &video_filter]);
    }
    if video || s.mode == "audio" {
        // Keep the same bitrate and sample clock, but avoid the expensive
        // two-loop quantizer on the latency-sensitive streaming path.
        cmd.args(["-aac_coder", "fast"]);
        let (filter, packets) = aac_filters(start, pair[1]);
        cmd.args([
            "-b:a", "192k", "-ac", "2", "-af", &filter, "-bsf:a", &packets,
        ]);
    } else {
        cmd.args(["-bsf:a", &trim]);
    }
    // Preserve a common presentation clock across independently requested segments.
    cmd.args(["-avoid_negative_ts", "disabled", "-output_ts_offset", "1"]);
    if s.fmp4 {
        // Flush subfragments while encoding audio so the client can download
        // a long GOP before its final packet. HLS boundaries stay keyframes.
        if s.mode == "audio" {
            cmd.args(["-frag_duration", "500000"]);
        }
        if s.vision.is_some() {
            // Preserve the Dolby Vision configuration record in the init segment.
            cmd.args(["-strict", "unofficial"]);
        }
        cmd.args([
            "-tag:v",
            if s.av1 {
                "av01"
            } else if s.vision == Some(5) {
                "dvh1"
            } else {
                "hvc1"
            },
            "-movflags",
            if s.delay_moov {
                // AC-3 and E-AC-3 sample descriptions require the first packet.
                "+empty_moov+delay_moov+default_base_moof+frag_keyframe+frag_discont+skip_trailer"
            } else {
                "+empty_moov+default_base_moof+frag_keyframe+frag_discont+skip_trailer"
            },
            // A shared init cannot carry a different edit list for every open GOP.
            // Keep original decode times in tfdt when delaying the Dolby header.
            "-use_editlist",
            if s.delay_moov { "0" } else { "1" },
            "-f",
            "mp4",
        ]);
    } else {
        // Every independently muxed TS segment restarts its continuity counters.
        cmd.args([
            "-muxdelay",
            "0",
            "-mpegts_flags",
            "+initial_discontinuity",
            "-f",
            "mpegts",
        ]);
    }
    let mut child = cmd
        .arg("pipe:1")
        .spawn()
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    s.feed(&mut child, slice);
    let mut stdout = child.stdout.take().unwrap();
    if s.fmp4 {
        let bytes = tokio::time::timeout(Duration::from_secs(12), read_init(&mut stdout))
            .await
            .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        if init {
            return Ok((headers, bytes).into_response());
        }
    }
    let mut reader = ReaderStream::with_capacity(stdout, 65536);
    let first = tokio::time::timeout(Duration::from_secs(12), reader.next())
        .await
        .ok()
        .flatten()
        .and_then(|r| r.ok())
        .ok_or(StatusCode::BAD_GATEWAY)?;
    // Dropping the HTTP body on a seek drops the process and its permits as well.
    // Forward chunks immediately. Only publish a replay after EOF and a clean exit.
    let stream = futures_util::stream::try_unfold(
        (Some(first), reader, child, Some(Vec::new()), slot, guard),
        move |(first, mut reader, mut child, mut copy, slot, guard)| {
            let session = s.clone();
            async move {
                let chunk = match first {
                    Some(bytes) => bytes,
                    None => match reader.next().await.transpose()? {
                        Some(bytes) => bytes,
                        None => {
                            if !child.wait().await?.success() {
                                return Err(std::io::Error::other("incomplete media segment"));
                            }
                            if let Some(data) = copy {
                                recent::RECENT
                                    .lock()
                                    .unwrap()
                                    .insert(&session, index, data.into());
                            }
                            return Ok(None);
                        }
                    },
                };
                if let Some(data) = &mut copy {
                    if data.len() + chunk.len() <= recent::MAX_SEGMENT {
                        data.extend_from_slice(&chunk);
                    } else {
                        copy = None;
                    }
                }
                Ok(Some((chunk, (None, reader, child, copy, slot, guard))))
            }
        },
    );
    Ok((headers, Body::from_stream(stream)).into_response())
}
async fn preview(s: Arc<Session>, seconds: u32) -> Http {
    let seq = s.preview.fetch_add(1, Relaxed) + 1;
    let _slot = PREVIEWS.acquire().await.unwrap();
    if AtomicU64::load(&s.preview, Relaxed) != seq {
        return Err(StatusCode::CONFLICT);
    }
    let _guard = metrics::Counter::enter(&metrics::CHILDREN);
    let mut cmd = process("ffmpeg");
    cmd.args(["-threads", "1"]);
    if s.clusters.is_some() {
        cmd.args(["-skip_frame", "nokey"]);
    }
    let slice = s.input(&mut cmd, seconds.into(), f64::from(seconds) + 1., false);
    let mut child = cmd
        .args([
            "-frames:v",
            "1",
            "-vf",
            "setpts=PTS-STARTPTS,scale=320:-2",
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
            "pipe:1",
        ])
        .spawn()
        .map_err(|_| StatusCode::NOT_FOUND)?;
    s.feed(&mut child, slice);
    let out = tokio::time::timeout(Duration::from_secs(6), child.wait_with_output()).await;
    if let Ok(Ok(v)) = out
        && v.status.success()
        && !v.stdout.is_empty()
        && AtomicU64::load(&s.preview, Relaxed) == seq
    {
        return Ok(([(header::CONTENT_TYPE, "image/jpeg")], v.stdout).into_response());
    }
    Err(StatusCode::NOT_FOUND)
}

#[cfg(test)]
mod tests;
