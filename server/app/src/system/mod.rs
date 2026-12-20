use crate::db;
use crate::metrics::Diagnostics;
use crate::mymedia::v1::Task;
use connectrpc::ConnectError;
use mymedia_core::Budget;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub(crate) struct System {
    pub(crate) reads: crate::cache::reads::Reads,
    tuned: tokio::sync::OnceCell<()>,
    pub(crate) search: crate::search::Search,
    pub(crate) pool: OnceLock<db::Db>,
    pub(crate) wake: tokio::sync::Notify,
    pub(crate) setup_lock: tokio::sync::Mutex<()>,
    pub(crate) budget: Budget,
    pub(crate) scans: Arc<tokio::sync::Semaphore>,
    pub(crate) diagnostics: Diagnostics,
    pub(crate) events: tokio::sync::watch::Sender<Option<Vec<Task>>>,
}

impl System {
    pub(crate) fn new(url: Option<String>) -> Self {
        let pool = OnceLock::new();
        if let Some(url) = url.filter(|s| !s.is_empty()) {
            let _ = pool.set(db::pool(url));
        }
        Self {
            reads: Default::default(),
            tuned: Default::default(),
            pool,
            search: Default::default(),
            budget: Budget::new(2, 1),
            scans: Arc::new(tokio::sync::Semaphore::new(4)),
            diagnostics: Default::default(),
            wake: Default::default(),
            setup_lock: Default::default(),
            events: tokio::sync::watch::channel(Some(vec![])).0,
        }
    }
    pub(crate) async fn ready(&self) -> db::Result<&db::Db> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("尚未配置数据库"))?;
        let mut c = db::connection(pool).await?;
        db::require_current(&mut c).await?;
        self.tuned
            .get_or_try_init(|| crate::jobs::background::tune(&mut c))
            .await?;
        Ok(pool)
    }
    pub(crate) async fn conn(&self) -> db::Result<db::Conn> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("请先配置数据库"))?;
        let mut c = db::connection(pool).await?;
        db::require_current(&mut c).await?;
        self.tuned
            .get_or_try_init(|| crate::jobs::background::tune(&mut c))
            .await?;
        Ok(c)
    }
    pub(crate) async fn probe(&self) -> (&'static str, Option<db::Settings>) {
        let Some(pool) = self.pool.get() else {
            return ("unconfigured", None);
        };
        let Some(_permit) = self.budget.try_acquire(false) else {
            return ("busy", None);
        };
        let probe = async {
            let mut c = db::connection(pool).await?;
            match db::upgrade_existing(&mut c).await? {
                db::CURRENT => Ok::<_, ConnectError>(Some(db::settings(&mut c).await?)),
                _ => Ok(None),
            }
        };
        match tokio::time::timeout(Duration::from_secs(3), probe).await {
            Ok(Ok(v)) => ("connected", v),
            Ok(Err(e)) if e.code == connectrpc::ErrorCode::FailedPrecondition => {
                ("incompatible", None)
            }
            _ => ("unavailable", None),
        }
    }

    #[cfg(test)]
    pub(crate) async fn database_status(&self) -> &'static str {
        self.probe().await.0
    }
}

#[cfg(test)]
mod tests;
