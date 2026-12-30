use crate::infrastructure::services;
use crate::mymedia::v1::Candidate;
use redis::{Client, aio::MultiplexedConnection, cmd};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use tokio::time::timeout;

const LIMIT: usize = 16 * 1024;
const DEADLINE: Duration = Duration::from_millis(100);
static EPOCH: AtomicU64 = AtomicU64::new(0);

pub(crate) fn invalidate() {
    EPOCH.fetch_add(1, Relaxed);
}

pub(crate) struct Cache {
    connection: MultiplexedConnection,
    slot: String,
    digest: String,
}

// Direct mapping bounds payloads to 256 * 16 KiB even across restarts.
// The full digest in each value keeps slot collisions from returning unrelated hits.
impl Cache {
    pub(crate) async fn open(fields: &[&str]) -> Option<Self> {
        let connection = timeout(DEADLINE, async {
            let info = services::valkey_connection().await?;
            Client::open(info)
                .ok()?
                .get_multiplexed_async_connection()
                .await
                .ok()
        })
        .await
        .ok()??;
        let data = serde_json::to_vec(&(
            fields,
            EPOCH.load(Relaxed),
            crate::infrastructure::telemetry::STARTED.timestamp_nanos_opt(),
        ))
        .ok()?;
        let digest = blake3::hash(&data).to_hex().to_string();
        Some(Self {
            connection,
            slot: format!("mymedia:v1:candidates:{}", &digest[..2]),
            digest,
        })
    }

    pub(crate) async fn read(&mut self) -> Option<Vec<Candidate>> {
        let bytes = timeout(
            DEADLINE,
            cmd("GETRANGE")
                .arg(&self.slot)
                .arg(0)
                .arg(LIMIT)
                .query_async::<Vec<u8>>(&mut self.connection),
        )
        .await
        .ok()?
        .ok()?;
        if bytes.len() > LIMIT {
            return None;
        }
        serde_json::from_slice(bytes.strip_prefix(self.digest.as_bytes())?).ok()
    }

    pub(crate) async fn fill(self, matches: &[Candidate]) {
        if matches.is_empty() {
            return;
        }
        let mut data = self.digest.into_bytes();
        if serde_json::to_writer(&mut data, matches).is_err() || data.len() > LIMIT {
            return;
        }
        let mut connection = self.connection;
        let _ = timeout(DEADLINE, async {
            let info = cmd("INFO")
                .arg("memory")
                .query_async::<String>(&mut connection)
                .await
                .ok()?;
            let budget = std::env::var("MYMEDIA_VALKEY_MEMORY_BUDGET")
                .ok()
                .and_then(|v| v.parse().ok());
            if !headroom(&info, budget) {
                return None;
            }
            cmd("SET")
                .arg(self.slot)
                .arg(data)
                .arg("EX")
                .arg(300)
                .query_async::<()>(&mut connection)
                .await
                .ok()
        })
        .await;
    }
}

fn headroom(info: &str, budget: Option<u64>) -> bool {
    let value = |name: &str| info.lines().find_map(|line| line.strip_prefix(name));
    let memory = |name: &str| value(name)?.parse::<u64>().ok();
    let limit = match (memory("maxmemory:"), budget) {
        (Some(0), Some(bytes)) => Some(bytes),
        (Some(n), Some(bytes)) => Some(n.min(bytes)),
        (n, _) => n,
    };
    matches!((value("maxmemory_policy:"),memory("used_memory:"),limit),
        (Some("noeviction"),Some(used),Some(limit)) if used.saturating_add(1024*1024) < limit - limit/5)
}

#[cfg(test)]
#[path = "../../../../../tests/app/infrastructure/cache/candidates/tests.rs"]
mod tests;
