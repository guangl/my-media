use super::{Entry, SESSIONS};
use crate::{db, viewing::Data};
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

struct Sample {
    start: Instant,
    latest: Instant,
    bytes: u64,
}
impl Entry {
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
         "sourceBitrate":e.source_bitrate,
         "mediaBitrate":e.media_bitrate.filter(|(at,_)| at.elapsed().as_secs() < 10).map(|(_,bps)| bps)})
 }).collect();
    let query=sql_query("SELECT coalesce(jsonb_agg(a||jsonb_build_object('title',coalesce(nullif(c.fields->>'title',''),c.series),'season',c.season,'episode',c.episode,
    'device',p.device,'duration',p.duration,'position',p.position,'started',p.started_at) ORDER BY p.started_at DESC),'[]')::text AS data
    FROM jsonb_array_elements($1::jsonb) a JOIN mymedia.play_session p ON p.id=(a->>'id')::uuid JOIN mymedia.catalog c ON c.id=p.item_id")
    .bind::<Text,_>(Value::Array(active).to_string());
    let result = diesel_async::RunQueryDsl::get_result::<Data>(query, c)
        .await
        .map_err(db::offline)?;
    serde_json::from_str(&result.data).map_err(db::offline)
}

pub(crate) fn in_use(path: &std::path::Path) -> bool {
    SESSIONS.lock().unwrap().values().any(|entry| {
        entry.activity().elapsed().as_secs() < 45
            && (std::path::Path::new(&entry.session.path) == path
                || entry
                    .session
                    .companions
                    .iter()
                    .any(|track| std::path::Path::new(&track.path) == path)
                || entry.session.sidecars.iter().any(|p| p == path))
    })
}
