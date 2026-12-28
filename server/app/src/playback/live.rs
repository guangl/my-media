use super::{Entry, SESSIONS};
use crate::{infrastructure::db, infrastructure::db::ValueRow};
use axum::body::Body;
use diesel::{sql_query, sql_types::Text};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};
use tokio_stream::StreamExt;

#[derive(Default)]
pub(super) struct Transfer {
    stopped: AtomicBool,
    bytes: AtomicU64,
    pub(super) faults: AtomicU64,
    recent: std::sync::Mutex<Option<Sample>>,
}

#[derive(Default)]
pub(crate) struct Reading {
    pub buffer: Option<u32>,
    pub bitrate: Option<u32>,
    pub drops: Option<u32>,
    pub prefetched: Option<u32>,
    pub waiting: bool,
    pub playing: bool,
}

#[derive(Default)]
pub(super) struct Health {
    drops: Option<u32>,
    prefetched: Option<u32>,
    low: bool,
    incident: Option<(Instant, &'static str)>,
}

impl Health {
    fn active(&self, now: Instant) -> Option<&'static str> {
        self.incident
            .filter(|(at, _)| now.saturating_duration_since(*at).as_secs() < 30)
            .map(|(_, reason)| reason)
    }

    // Only contiguous live samples count. Queued progress replays carry no readings.
    pub(super) fn observe(
        &mut self,
        now: Instant,
        reading: &Reading,
        remaining: f64,
    ) -> Option<&'static str> {
        let dropped = reading
            .drops
            .zip(self.drops)
            .is_some_and(|(new, old)| new.saturating_sub(old) >= 3);
        self.drops = reading.drops;
        self.prefetched = reading.prefetched;
        let low = reading.playing && remaining > 10. && reading.buffer.is_some_and(|s| s < 2);
        let sustained = low && self.low;
        self.low = low;
        let reason = if reading.waiting {
            "播放停滞"
        } else if reading.playing && dropped {
            "连续丢帧"
        } else if sustained {
            "连续低缓冲"
        } else {
            return None;
        };
        let fresh = self.active(now) != Some(reason);
        self.incident = Some((now, reason));
        fresh.then_some(reason)
    }
}

struct Sample {
    start: Instant,
    latest: Instant,
    bytes: u64,
}
impl Entry {
    pub(super) fn diagnostic_snapshot(&self, reason: &str) -> String {
        let drops = self
            .health
            .drops
            .map_or_else(|| "未上报".to_owned(), |n| n.to_string());
        let bitrate = self
            .media_bitrate
            .map_or(self.source_bitrate, |(_, bps)| f64::from(bps));
        let buffer = self
            .buffer
            .map_or_else(|| "未上报".to_owned(), |n| format!("{n} 秒"));
        format!(
            "{reason} · {} · 缓冲 {buffer} · 丢帧 {drops} · 码率 {:.0} kbps · 传输 {} B/s",
            self.session.mode,
            bitrate / 1000.,
            self.transfer.speed()
        )
    }

    pub(super) fn diagnostics(&self) -> String {
        let buffer = self
            .buffer
            .map_or_else(|| "未上报".to_owned(), |s| format!("{s} 秒"));
        let bitrate = self.media_bitrate.map_or_else(
            || "未上报".to_owned(),
            |(_, bps)| format!("{} kbps", bps / 1000),
        );
        format!(
            "播放结束 · {} · 传输 {} 字节 · 结束时速率 {} B/s · 最近上报缓冲 {} · 媒体码率 {}",
            self.session.mode,
            self.transfer.bytes.load(Relaxed),
            self.transfer.speed(),
            buffer,
            bitrate
        )
    }
}

impl Transfer {
    pub(super) fn track(self: Arc<Self>, body: Body) -> Body {
        Body::from_stream(body.into_data_stream().take_while(move |chunk| {
            if self.stopped.load(Relaxed) {
                return false;
            }
            if let Ok(b) = chunk {
                self.bytes.fetch_add(b.len() as u64, Relaxed);
                let mut sample = self.recent.lock().unwrap();
                let now = Instant::now();
                if let Some(current) = sample.as_mut()
                    && now.duration_since(current.start).as_secs() < 5
                {
                    current.latest = now;
                    current.bytes += b.len() as u64;
                } else {
                    *sample = Some(Sample {
                        start: now,
                        latest: now,
                        bytes: b.len() as u64,
                    });
                }
            }
            true
        }))
    }
    // A single Range response may keep sending data for hours without another
    // request or a progress RPC (for example while downloading offline media).
    pub(super) fn latest(&self, request: Instant) -> Instant {
        self.recent
            .lock()
            .unwrap()
            .as_ref()
            .map_or(request, |sample| request.max(sample.latest))
    }

    fn speed(&self) -> u64 {
        self.recent
            .lock()
            .unwrap()
            .as_ref()
            .filter(|s| s.start.elapsed().as_secs() < 5)
            .map(|s| (s.bytes as f64 / s.start.elapsed().as_secs_f64().max(1.)) as u64)
            .unwrap_or_default()
    }
}
pub(crate) fn terminate(id: &str) -> bool {
    let mut entries = SESSIONS.lock().unwrap();
    let count = entries.len();
    entries.retain(|_, entry| {
        if entry.session.id != id {
            return true;
        }
        entry.transfer.stopped.store(true, Relaxed);
        false
    });
    entries.len() != count
}
pub(crate) async fn list(c: &mut db::Conn) -> db::Result<Value> {
    let active:Vec<_>=SESSIONS.lock().unwrap().values().filter(|e|e.activity().elapsed().as_secs()<14400).map(|e|{
  json!({"id":e.session.id,"mode":e.session.mode,"client":e.client,"idle":e.activity().elapsed().as_secs(),
         "bytes":e.transfer.bytes.load(Relaxed),"rate":e.transfer.speed(),"buffer":e.buffer,
         "sourceBitrate":e.source_bitrate,"prefetchedBytes":e.health.prefetched,
         "diagnosis":e.health.active(Instant::now()),"drops":e.health.drops,
         "mediaBitrate":e.media_bitrate.filter(|(at,_)| at.elapsed().as_secs() < 10).map(|(_,bps)| bps)})
 }).collect();
    let query = sql_query(
        "SELECT p.id,coalesce(nullif(c.meta_title,''),c.series) AS title,c.season,c.episode,
    p.device,p.duration,p.position,p.started_at AS started
    FROM mymedia.play_session p JOIN mymedia.catalog_item c ON c.id=p.item_id
    WHERE p.id=ANY($1::text[]::uuid[]) ORDER BY p.started_at DESC",
    )
    .bind::<diesel::sql_types::Array<Text>, _>(
        active
            .iter()
            .filter_map(|v| v["id"].as_str())
            .collect::<Vec<_>>(),
    );
    let result = diesel_async::RunQueryDsl::load::<ValueRow>(query, c)
        .await
        .map_err(db::offline)?;
    let mut rows: Vec<Value> = result.into_iter().map(|r| r.data).collect();
    for row in &mut rows {
        if let Some(Value::Object(session)) = active.iter().find(|a| a["id"] == row["id"]) {
            row.as_object_mut().unwrap().extend(session.clone());
        }
    }
    Ok(Value::Array(rows))
}

pub(crate) fn in_use(path: &std::path::Path) -> bool {
    SESSIONS.lock().unwrap().values().any(|entry| {
        entry.active()
            && (std::path::Path::new(&entry.session.path) == path
                || entry
                    .session
                    .companions
                    .iter()
                    .any(|track| std::path::Path::new(&track.path) == path)
                || entry.session.sidecars.iter().any(|p| p == path))
    })
}
