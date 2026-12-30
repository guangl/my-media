use crate::{
    infrastructure::db,
    media::{
        self,
        bandwidth::{Input, Source},
        discs,
    },
};
use axum::http::StatusCode;
pub use delivery::deliver;
pub(crate) use inspection::warm_tracks;
use media_format_core::Container;
pub use open::start;
use serde_json::Value;
use std::{
    collections::HashMap,
    process::Stdio,
    sync::{Arc, LazyLock, Mutex, atomic::AtomicU64},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, BufReader},
    process::Command,
};

mod apple;
mod delivery;
mod downloads;
mod external_audio;
mod hls;
mod inspection;
pub(crate) mod live;
mod matroska;
pub(crate) mod menu;
mod open;
mod plan;
mod recent;
mod subtitles;

struct Session {
    playlist: Option<media::hls::Playlist>,
    container: Container,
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
        let source = self
            .reader
            .as_ref()
            .map(|reader| Source::Reader(reader).path());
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
    fn active(&self) -> bool {
        self.activity().elapsed() < Duration::from_secs(45)
    }

    fn activity(&self) -> Instant {
        self.transfer.latest(self.last)
    }
}

static SESSIONS: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Default::default);

fn register(token: String, session: Session, client: String, source_bitrate: f64) {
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
            source_bitrate,
            media_bitrate: None,
            health: Default::default(),
            transfer: Arc::default(),
            last: Instant::now(),
        },
    );
}
pub(crate) fn active() -> bool {
    SESSIONS.lock().unwrap().values().any(Entry::active)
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
    media::same(path, fp)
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
    media::probe::limit_network_input(cmd);
    cmd.env("no_proxy", "127.0.0.1")
        .args(["-protocol_whitelist", "http,tcp"]);
}
fn probe(source: Source<'_>) -> Command {
    let mut cmd = process("ffprobe");
    if matches!(source, Source::Reader(_)) {
        network(&mut cmd);
    }
    cmd
}
type Http = std::result::Result<axum::response::Response, StatusCode>;

#[cfg(test)]
#[path = "../../../tests/app/playback/tests.rs"]
mod tests;
