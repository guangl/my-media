use super::SESSIONS;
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
    recent: std::sync::Mutex<Option<(Instant, u64)>>,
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
                if sample.is_none_or(|(t, _)| t.elapsed().as_secs() >= 5) {
                    *sample = Some((Instant::now(), 0))
                }
                if let Some((_, n)) = sample.as_mut() {
                    *n += b.len() as u64
                }
            }
            true
        }))
    }
    fn speed(&self) -> u64 {
        self.recent
            .lock()
            .unwrap()
            .filter(|(t, _)| t.elapsed().as_secs() < 5)
            .map(|(t, n)| (n as f64 / t.elapsed().as_secs_f64().max(1.)) as u64)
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
    let active:Vec<_>=SESSIONS.lock().unwrap().values().filter(|e|e.last.elapsed().as_secs()<14400).map(|e|{
  json!({"id":e.session.id,"mode":e.session.mode,"client":e.client,"idle":e.last.elapsed().as_secs(),
         "bytes":e.transfer.bytes.load(Relaxed),"rate":e.transfer.speed(),"buffer":e.buffer})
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
        entry.last.elapsed().as_secs() < 45
            && (std::path::Path::new(&entry.session.path) == path
                || entry.session.sidecars.iter().any(|p| p == path))
    })
}
