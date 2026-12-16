//! One isolated navigation VM per playback session. Only menu snapshots go
//! through FFmpeg. Title playback returns to the original Range/HLS pipeline.
use super::{Http, SESSIONS, now_valid};
use crate::scanner::discs::native;
use axum::{
    body::Body,
    extract::Path,
    http::{Response, StatusCode},
};
use std::{
    env, io,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
    sync::{Mutex, Semaphore, SemaphorePermit},
    time::timeout,
};

static ACTIVE: Semaphore = Semaphore::const_new(4);

#[derive(Default)]
pub(super) struct Menu(Arc<Mutex<Option<Vm>>>);
struct Vm {
    last: Instant,
    _slot: SemaphorePermit<'static>,
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Vm {
    fn start(path: &str, dvd: bool, slot: SemaphorePermit<'static>) -> io::Result<Self> {
        let mut cmd = native::helper()?;
        if !dvd
            && let Some(root) = env::var_os("MYMEDIA_BDJ_ROOT")
            && let Ok(trusted) = std::fs::canonicalize(root)
            && trusted.is_dir()
            && std::fs::canonicalize(path)?.starts_with(&trusted)
        {
            cmd.env("MYMEDIA_ALLOW_BDJ", "1");
        }
        let mut child = cmd
            .arg("menu")
            .arg(if dvd { "dvd" } else { "bd" })
            .arg(path)
            .spawn()?;
        let output = BufReader::new(child.stdout.take().unwrap());
        Ok(Self {
            child,
            output,
            last: Instant::now(),
            _slot: slot,
        })
    }
    async fn press(&mut self, key: u32) -> io::Result<Response<Body>> {
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{key}\n").as_bytes())
            .await?;
        let mut line = String::new();
        (&mut self.output).take(120).read_line(&mut line).await?;
        let bad = || io::Error::other("invalid menu state");
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let [title, ms, button, sample, overlay] = fields.as_slice() else {
            return Err(bad());
        };
        if !line.ends_with('\n')
            || title.len() > 10
            || !title
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(bad());
        }
        let ms = ms.parse::<u64>().map_err(|_| bad())?;
        let button = button.parse::<u32>().map_err(|_| bad())?;
        let sample = sample.parse::<usize>().map_err(|_| bad())?;
        let overlay = overlay.parse::<usize>().map_err(|_| bad())?;
        if sample > 4 << 20 || overlay > 36 << 20 {
            return Err(bad());
        }
        let mut video = vec![0; sample];
        self.output.read_exact(&mut video).await?;
        let mut png = vec![0; overlay];
        self.output.read_exact(&mut png).await?;
        let mut body = poster(video).await.unwrap_or_default();
        let size = body.len();
        body.extend_from_slice(&png);
        Response::builder()
            .header("Cache-Control", "no-store")
            .header("Content-Type", "application/octet-stream")
            .header("X-Disc-Title", *title)
            .header("X-Disc-Time", ms)
            .header("X-Disc-Button", button)
            .header("X-Disc-Background", size)
            .body(Body::from(body))
            .map_err(io::Error::other)
    }
}
async fn poster(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.is_empty() {
        return None;
    }
    let mut child = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-threads",
            "1",
            "-protocol_whitelist",
            "pipe",
            "-format_whitelist",
            "mpeg,mpegts",
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            "-vf",
            "scale=960:-2",
            "-c:v",
            "mjpeg",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let (_, result) = tokio::join!(
        async move { stdin.write_all(&bytes).await },
        child.wait_with_output()
    );
    Some(result.ok()?.stdout)
}
pub(crate) async fn command(Path((token, action)): Path<(String, String)>) -> Http {
    let key = match action.as_str() {
        "open" => 0,
        "top" => 10,
        "popup" => 11,
        "up" => 12,
        "down" => 13,
        "left" => 14,
        "right" => 15,
        "enter" => 16,
        "red" => 403,
        "green" => 404,
        "yellow" => 405,
        "blue" => 406,
        "refresh" => 65535,
        "close" => 999,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let session = {
        let mut entries = SESSIONS.lock().unwrap();
        let entry = entries.get_mut(&token).ok_or(StatusCode::NOT_FOUND)?;
        if entry.last.elapsed() > Duration::from_secs(14400) {
            return Err(StatusCode::GONE);
        }
        entry.last = Instant::now();
        entry.session.clone()
    };
    let layout = session.disc.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let mut state = session
        .menu
        .0
        .try_lock()
        .map_err(|_| StatusCode::CONFLICT)?;
    let mut vm = state.take();
    if key == 999 {
        if let Some(mut worker) = vm {
            drop(worker.child.stdin.take());
            let _ = timeout(Duration::from_secs(2), worker.child.wait()).await;
        }
        return Ok(Response::new(Body::empty()));
    }
    if !now_valid(&session.path, &session.fp) {
        return Err(StatusCode::GONE);
    }
    if key == 0 {
        drop(vm);
        let slot = ACTIVE
            .try_acquire()
            .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
        vm = Some(
            Vm::start(&session.path, layout.name.starts_with("VTS_"), slot)
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?,
        );
        let weak = Arc::downgrade(&session.menu.0);
        let pid = vm.as_ref().and_then(|v| v.child.id());
        tokio::spawn(async move {
            let expiry = Duration::from_secs(80);
            let mut delay = expiry;
            loop {
                tokio::time::sleep(delay).await;
                let Some(menu) = weak.upgrade() else { break };
                let mut state = menu.lock().await;
                let Some(worker) = state.as_ref().filter(|w| w.child.id() == pid) else {
                    break;
                };
                if let Some(left) = expiry.checked_sub(worker.last.elapsed()) {
                    delay = left;
                } else {
                    state.take();
                    break;
                }
            }
        });
    }
    let mut vm = vm.ok_or(StatusCode::GONE)?;
    let response = timeout(Duration::from_secs(15), vm.press(key))
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?;
    match response {
        Ok(mut response) => {
            if response.headers()["X-Disc-Title"] == layout.main {
                response
                    .headers_mut()
                    .insert("X-Disc-Title", "main".parse().unwrap());
            }
            vm.last = Instant::now();
            *state = Some(vm);
            Ok(response)
        }
        Err(_) => Err(
            match timeout(Duration::from_secs(1), vm.child.wait())
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|s| s.code())
            {
                Some(6) => StatusCode::FORBIDDEN,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            },
        ),
    }
}
