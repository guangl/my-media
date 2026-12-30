use super::{active, matroska, number, probe};
use crate::{
    infrastructure::db::TupleRow,
    infrastructure::db::{self, Database, Result, invalid},
    infrastructure::telemetry,
    media::{
        self,
        bandwidth::{Input, Source},
        discs,
        probe::{cached_tracks, persist_probe, probe_file},
    },
};
use axum::body::Bytes;
use diesel::sql_query;
use diesel_async::RunQueryDsl;
use media_format_core::Container;
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::{Semaphore, SemaphorePermit},
    time::timeout,
};

static PROBES: Semaphore = Semaphore::const_new(2);
static WAITING: Semaphore = Semaphore::const_new(12);

// Let short bursts share the two probes without holding a database connection.
// Dropping the future on cancellation releases the queue slot and FIFO wait.
pub(super) async fn acquire_probe<'a>(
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

// Cache only the embedded metadata of ordinary files. Session authorization,
// file identity and external tracks are checked afresh on every open.
#[derive(Default)]
pub(super) struct ProbeCache {
    entries: VecDeque<(String, String, Bytes)>,
}

impl ProbeCache {
    pub(super) fn get(&self, path: &str, fp: &str) -> Option<Bytes> {
        self.entries
            .iter()
            .find(|(p, f, _)| p == path && f == fp)
            .map(|(_, _, data)| data.clone())
    }

    pub(super) fn insert(&mut self, path: &str, fp: &str, data: Bytes) {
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

pub(super) async fn reserve() -> Result<SemaphorePermit<'static>> {
    acquire_probe(&PROBES, &WAITING, Duration::from_secs(10)).await
}

// Only publish new metadata after the caller has revalidated the file.
pub(super) async fn load(
    path: &str,
    fp: &str,
    reader: Option<&Input>,
) -> Result<(Value, Option<Bytes>)> {
    if let Some(reader) = reader {
        let raw = probe_source(Source::Reader(reader)).await?;
        let info = serde_json::from_slice(&raw).map_err(|_| invalid("无法读取轨道"))?;
        return Ok((info, None));
    }
    let cached = PROBE_CACHE.lock().unwrap().get(path, fp);
    if let Some(raw) = cached {
        let info = serde_json::from_slice(&raw).map_err(|_| invalid("无法读取轨道"))?;
        return Ok((info, None));
    }
    let version = fp.rsplit_once(':').map_or(fp, |(v, _)| v);
    if let Some((info, raw)) = cached_tracks(path, version).await {
        return Ok((info, Some(Bytes::from(raw))));
    }
    let raw = probe_bytes(path).await?;
    let info = serde_json::from_slice(&raw).map_err(|_| invalid("无法读取轨道"))?;
    persist_probe(path, version, &raw).await;
    Ok((info, Some(raw)))
}

pub(super) fn remember(path: &str, fp: &str, raw: Bytes) {
    PROBE_CACHE.lock().unwrap().insert(path, fp, raw);
}

// Upgrade existing libraries gradually. Fresh scans populate the same cache directly.
pub(crate) async fn warm_tracks(database: Arc<Database>) {
    if !crate::library::auto_import() {
        return;
    }
    loop {
        tokio::time::sleep(Duration::from_secs(45)).await;
        if warm_missing(&database).await {
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    }
}

// A failed catalogue read retries on the short interval. A completed pass
// backs off for an hour even if a particular file could not be inspected.
async fn warm_missing(database: &Database) -> bool {
    let Ok(pool) = database.ready().await else {
        return false;
    };
    let Ok(mut conn) = db::connection(pool).await else {
        return false;
    };
    let rows=sql_query("SELECT c.path, c.fingerprint FROM mymedia.catalog_item c
  JOIN mymedia.library l ON l.id=c.library_id WHERE NOT l.retired AND l.kind IN ('anime','series','movie','documentary')
  AND NOT c.root=ANY(l.unavailable) AND c.root=ANY(l.roots) AND NOT c.removed AND NOT c.held
  AND c.problem='' AND c.missing_since IS NULL ORDER BY c.added_at DESC").load::<TupleRow>(&mut *conn).await;
    drop(conn);
    let Ok(rows) = rows else { return false };
    for row in rows {
        let Ok((path, fp)) = serde_json::from_value::<(String, String)>(row.data) else {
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
        if media::same(&path, &fp)
            && let Ok(bytes) = probe_bytes(&path).await
            && media::same(&path, &fp)
        {
            persist_probe(&path, version, &bytes).await;
        }
    }
    true
}

#[cfg(test)]
#[path = "../../../tests/app/playback/inspection/tests.rs"]
mod tests;

pub(super) async fn inspect(path: &str) -> Result<Value> {
    serde_json::from_slice(&probe_bytes(path).await?).map_err(|_| invalid("无法读取轨道"))
}

pub(super) async fn probe_bytes(path: &str) -> Result<Bytes> {
    probe_source(Source::File(path)).await
}

async fn probe_source(input: Source<'_>) -> Result<Bytes> {
    let path = input.path();
    if Container::path(path).elementary() || media::hls::manifest(path) {
        return media::probe::inspect(path)
            .await
            .filter(|out| out.status.success())
            .map(|out| Bytes::from(out.stdout))
            .ok_or_else(|| invalid("无法读取视频轨道"));
    }
    let _guard = telemetry::Counter::enter(&telemetry::CHILDREN);
    let out=tokio::time::timeout(Duration::from_secs(12),probe(input).args(["-show_entries","format=format_name,start_time,duration,bit_rate:stream=codec_type,codec_name,profile,pix_fmt,codec_tag_string,avg_frame_rate,width,height,channels,sample_rate,bit_rate:stream_side_data=side_data_type,dv_profile:stream_tags=language,title:stream_disposition=attached_pic,comment,forced,hearing_impaired:chapter=start_time:chapter_tags=title","-of","json","-i",path]).output()).await;
    if let Ok(Ok(v)) = out
        && v.status.success()
    {
        return Ok(Bytes::from(v.stdout));
    }
    Err(invalid("无法打开视频或探测超时"))
}
pub(super) async fn duration(
    container: Container,
    path: &str,
    info: &Value,
    streams: &[Value],
    video: &Value,
    embedded: Option<usize>,
) -> Result<f64> {
    let format = &info["format"];
    let mut duration = number(&format["duration"]);
    if duration <= 0. && container.elementary() {
        duration = media_probe_core::elementary_duration(video).unwrap_or_default();
    }
    if !duration.is_finite() || duration <= 0. {
        return Err(invalid("无有效时长"));
    }
    if matches!(container, Container::Matroska | Container::WebM)
        && let Some(audio) = embedded
        && let Some(end) = matroska::playable_end(
            path,
            streams,
            audio,
            duration,
            number(&format["start_time"]),
        )
        .await
    {
        return Ok(end);
    }
    Ok(duration)
}

// A segment begins on an actual keyframe. No assumed byte/time mapping.
pub(super) async fn boundaries(
    fp: &str,
    input: Source<'_>,
    duration: f64,
    origin: f64,
) -> Result<(Vec<f64>, Option<matroska::Clusters>)> {
    let _guard = telemetry::Counter::enter(&telemetry::CHILDREN);
    let path = input.path();
    let source = path.to_owned();
    let version = fp.rsplit_once(':').map_or(fp, |v| v.0).to_owned();
    if let Ok(Some(points)) =
        tokio::task::spawn_blocking(move || matroska::lookup(&source, &version, duration, origin))
            .await
    {
        return Ok(points);
    }
    let bad = || invalid("无法读取关键帧索引");
    let mut child = probe(input)
        .args([
            "-select_streams",
            "V:0",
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
