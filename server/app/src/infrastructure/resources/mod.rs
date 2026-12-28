//! Coordinate tool concurrency and short periods of interactive playback priority.
use crate::infrastructure::telemetry::{CHILDREN, Counter};
use std::path::Path;
use std::sync::{LazyLock, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Semaphore, SemaphorePermit};

#[cfg(test)]
#[path = "../../../../tests/app/infrastructure/resources/tests.rs"]
mod tests;

// Observe the live registry directly. Never cache a file-use decision across
// a preview and a destructive operation, or keep a second list of sessions.
pub(crate) struct PlaybackUsage {
    pub active: fn() -> bool,
    pub in_use: fn(&Path) -> bool,
}

static PLAYBACK: OnceLock<PlaybackUsage> = OnceLock::new();

pub(crate) fn observe_playback(usage: PlaybackUsage) {
    assert!(
        PLAYBACK.set(usage).is_ok(),
        "playback monitor already installed"
    );
}

pub(crate) fn playback_active() -> bool {
    PLAYBACK.get().is_some_and(|usage| (usage.active)())
}

pub(crate) fn in_use(path: &Path) -> bool {
    PLAYBACK.get().is_some_and(|usage| (usage.in_use)(path))
}

pub(crate) const SMOOTH_FOR: Duration = Duration::from_secs(3);
pub(crate) fn interactive_until() -> Instant {
    *INTERACTIVE_UNTIL.lock().unwrap()
}
// Short, non-accumulating window. A background operation waits only once
// per work unit so continuous seeks cannot starve it.
static INTERACTIVE_UNTIL: LazyLock<StdMutex<Instant>> =
    LazyLock::new(|| StdMutex::new(Instant::now() - SMOOTH_FOR));
pub(crate) const INTERACTIVE_WINDOW: Duration = Duration::from_millis(120);

pub(crate) fn prioritize_playback() {
    *INTERACTIVE_UNTIL.lock().unwrap() = Instant::now() + INTERACTIVE_WINDOW;
}

pub(crate) fn interactive_delay() -> Duration {
    interactive_until().saturating_duration_since(Instant::now())
}

pub(crate) async fn yield_to_playback() {
    let delay = interactive_delay();
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
}

// Long decodes share two of four background slots. Acquire the narrower
// permit first so waiting analysis never takes capacity from ingest.
static BACKGROUND: Semaphore = Semaphore::const_new(4);
static ANALYSIS: Semaphore = Semaphore::const_new(2);

pub(crate) struct ChildSlot {
    _count: Counter,
    _slot: SemaphorePermit<'static>,
    _analysis: Option<SemaphorePermit<'static>>,
}

pub(crate) async fn background_child(analysis: bool) -> ChildSlot {
    let analysis = if analysis {
        Some(ANALYSIS.acquire().await.expect("static semaphore"))
    } else {
        None
    };
    let slot = BACKGROUND.acquire().await.expect("static semaphore");
    // Playback may have started while this tool waited for a slot.
    // Yield once here rather than repeatedly deferring a waiting child.
    yield_to_playback().await;
    ChildSlot {
        _count: Counter::enter(&CHILDREN),
        _slot: slot,
        _analysis: analysis,
    }
}

// A lone recognizer may use up to half the logical CPUs. Keep the
// previous two-thread budget when competing with playback or analysis.
fn speech_threads(cpus: usize, busy: bool) -> usize {
    if busy { 2 } else { (cpus / 2).clamp(2, 4) }
}

pub(crate) fn whisper_threads() -> String {
    speech_threads(
        std::thread::available_parallelism().map_or(2, usize::from),
        playback_active() || ANALYSIS.available_permits() == 0 || !interactive_delay().is_zero(),
    )
    .to_string()
}

pub async fn tool(program: &str, args: &[&str]) -> bool {
    let _guard = background_child(false).await;
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .env("VIPS_CONCURRENCY", "1")
        .kill_on_drop(true)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    matches!(tokio::time::timeout(std::time::Duration::from_secs(10),cmd.status()).await,Ok(Ok(s)) if s.success())
}

#[derive(Default)]
pub(crate) struct Diagnostics {
    vips: ToolCheck,
    ffmpeg: ToolCheck,
}

#[derive(Default)]
enum Availability {
    #[default]
    Unknown,
    Available,
    RetryAt(Instant),
}

#[derive(Default)]
struct ToolCheck(Mutex<Availability>);

impl ToolCheck {
    // Keep successful probes for the lifetime of this process. A cold
    // executable can miss its deadline, so coalesce retries per tool.
    async fn check(&self, probe: impl Future<Output = bool>) -> bool {
        let mut state = self.0.lock().await;
        match *state {
            Availability::Available => return true,
            Availability::RetryAt(deadline) if Instant::now() < deadline => return false,
            _ => {}
        }
        let ok = probe.await;
        *state = if ok {
            Availability::Available
        } else {
            Availability::RetryAt(Instant::now() + Duration::from_secs(30))
        };
        ok
    }
}

impl Diagnostics {
    pub(crate) async fn status(&self) -> (bool, bool) {
        tokio::join!(
            self.vips.check(tool("vips", &["--version"])),
            self.ffmpeg.check(tool("ffmpeg", &["-version"]))
        )
    }
}

/// Offline smoke test using only tools shipped in the release image.
pub async fn check_images() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("mymedia-check-{}", std::process::id()));
    tokio::fs::create_dir(&dir).await?;
    let result = async {
        for ext in ["png", "jpg"] {
            let input = dir.join(format!("input.{ext}")).display().to_string();
            let output = dir.join(format!("output-{ext}.webp")).display().to_string();
            if !tool("vips", &["black", &input, "320", "180", "--bands", "3"]).await
                || !tool(
                    "vips",
                    &["thumbnail", &input, &format!("{output}[Q=82]"), "160"],
                )
                .await
                || !tool("vips", &["avg", &output]).await
            {
                return Err(std::io::Error::other("libvips 编解码失败"));
            }
            for (field, expected) in [("width", "160"), ("height", "90")] {
                let _guard = Counter::enter(&CHILDREN);
                let info = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    tokio::process::Command::new("vipsheader")
                        .args(["-f", field, &output])
                        .kill_on_drop(true)
                        .output(),
                )
                .await??;
                if !info.status.success()
                    || String::from_utf8_lossy(&info.stdout).trim() != expected
                {
                    return Err(std::io::Error::other("缩略图尺寸不符"));
                }
            }
            println!("{ext} -> WebP 160x90 OK");
        }
        Ok(())
    }
    .await;
    tokio::fs::remove_dir_all(dir).await?;
    result
}
