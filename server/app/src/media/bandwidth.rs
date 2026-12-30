//! Seekable input for FFprobe and FFmpeg. All requests for the same library
//! share one clock, including reconnects and concurrent checks.
use super::{discs, range};
use axum::{
    Router, body::Body, extract::Request, http::StatusCode, response::Response, routing::get,
};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, LazyLock, Mutex, Weak},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    net::TcpListener,
    sync::Mutex as AsyncMutex,
    task::JoinHandle,
    time::{Instant, sleep_until},
};
use tokio_stream::StreamExt;
use tokio_util::io::ReaderStream;

type Clock = AsyncMutex<Instant>;
static CLOCKS: LazyLock<Mutex<HashMap<String, Weak<Clock>>>> = LazyLock::new(Mutex::default);

fn shared(library: &str) -> Arc<Clock> {
    let mut clocks = CLOCKS.lock().unwrap();
    clocks.retain(|_, slot| slot.strong_count() > 0);
    let slot = clocks.entry(library.to_owned()).or_default();
    if let Some(clock) = slot.upgrade() {
        return clock;
    }
    let clock = Arc::new(AsyncMutex::new(Instant::now()));
    *slot = Arc::downgrade(&clock);
    clock
}

// Only a running local reader can authorize HTTP in a media subprocess.
// A caller-provided filename never grants access to a network protocol.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    File(&'a str),
    Reader(&'a Input),
}

impl<'a> Source<'a> {
    pub(crate) fn path(self) -> &'a str {
        match self {
            Self::File(path) => path,
            Self::Reader(input) => &input.url,
        }
    }
}

pub(crate) struct Input {
    url: String,
    listener: JoinHandle<()>,
}
impl Drop for Input {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

async fn bounded(
    request: Request,
    path: &str,
    stamp: &str,
    disc: Option<&discs::Layout>,
    clock: Arc<Clock>,
    mib: u32,
) -> Result<Response, StatusCode> {
    let response = range::original(path, stamp, disc, request).await?;
    if mib == 0 {
        return Ok(response);
    }
    let (headers, body) = response.into_parts();
    let (reader, mut writer) = tokio::io::duplex(32768);
    tokio::spawn(async move {
        let mut stream = body.into_data_stream();
        loop {
            // Reserve a read slot before polling the file stream. An idle
            // decoder cannot accumulate credit for a later burst.
            let mut next = clock.lock().await;
            sleep_until(*next).await;
            let Some(Ok(bytes)) = stream.next().await else {
                break;
            };
            *next = Instant::now()
                + Duration::from_secs_f64(bytes.len() as f64 / (mib as f64 * 1048576.));
            drop(next);
            if writer.write_all(&bytes).await.is_err() {
                break;
            }
        }
    });
    Ok(Response::from_parts(
        headers,
        Body::from_stream(ReaderStream::new(reader)),
    ))
}

impl Input {
    pub async fn start(
        library: &str,
        lease: &str,
        path: String,
        stamp: String,
        mib: u32,
    ) -> io::Result<Self> {
        let disc = if discs::image(&path) {
            Some(
                discs::title(&path, 1)
                    .await
                    .ok_or_else(|| io::Error::other("disc"))?
                    .layout,
            )
        } else {
            None
        };
        Self::serve(library, lease, path, stamp, mib, disc.map(Arc::new)).await
    }
    pub(crate) async fn optical(path: &str, layout: Arc<discs::Layout>) -> io::Result<Self> {
        let stamp = format!("{}:", super::version(&tokio::fs::metadata(path).await?));
        let mut token = [0u8; 32];
        tokio::io::AsyncReadExt::read_exact(
            &mut tokio::fs::File::open("/dev/urandom").await?,
            &mut token,
        )
        .await?;
        Self::serve(
            "",
            blake3::hash(&token).to_hex().as_str(),
            path.to_owned(),
            stamp,
            0,
            Some(layout),
        )
        .await
    }
    async fn serve(
        library: &str,
        lease: &str,
        path: String,
        stamp: String,
        mib: u32,
        disc: Option<Arc<discs::Layout>>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let route = format!("/{lease}");
        let url = format!("http://{}{route}", listener.local_addr()?);
        let clock = shared(library);
        let app = Router::new().route(
            &route,
            get(move |request: Request| async move {
                bounded(request, &path, &stamp, disc.as_deref(), clock, mib).await
            }),
        );
        let listener = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self { url, listener })
    }
}
