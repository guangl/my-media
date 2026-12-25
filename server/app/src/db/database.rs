use crate::db::{self, Db, wake::Wake};
use crate::mymedia::v1::ConfigureRequest;
use connectrpc::ConnectError;
use mymedia_core::Budget;
use std::sync::OnceLock;
use std::time::Duration;

/// Shared across startup and configuration. Workers can start before a pool exists.
#[derive(Default)]
pub(crate) struct Database {
    pool: OnceLock<Db>,
    pub(super) endpoint: OnceLock<String>,
    pub(crate) wake: Wake,
    tuned: tokio::sync::OnceCell<()>,
    setup_lock: tokio::sync::Mutex<()>,
}

impl Database {
    pub(crate) fn new(url: Option<String>) -> Self {
        let database = Self::default();
        if let Some(url) = url.filter(|s| !s.is_empty()) {
            let _ = database.pool.set(db::pool(url.clone()));
            let _ = database.endpoint.set(url);
        }
        database
    }

    pub(crate) fn configured(&self) -> Option<&Db> {
        self.pool.get()
    }

    pub(crate) async fn ready(&self) -> db::Result<&db::Db> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("尚未配置数据库"))?;
        self.checked_connection(pool).await?;
        Ok(pool)
    }
    pub(crate) async fn conn(&self) -> db::Result<db::Conn> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("请先配置数据库"))?;
        self.checked_connection(pool).await
    }

    async fn checked_connection(&self, pool: &db::Db) -> db::Result<db::Conn> {
        let mut c = db::connection(pool).await?;
        db::require_current(&mut c).await?;
        self.tuned
            .get_or_try_init(|| db::limits::tune(&mut c))
            .await?;
        Ok(c)
    }
    pub(crate) async fn probe(&self, budget: &Budget) -> (&'static str, Option<db::Settings>) {
        let Some(pool) = self.pool.get() else {
            return ("unconfigured", None);
        };
        let Some(_permit) = budget.try_acquire(false) else {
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

    pub(crate) async fn setup(&self, budget: &Budget, r: ConfigureRequest) -> db::Result<()> {
        let _permit = budget
            .try_acquire(false)
            .ok_or_else(|| ConnectError::resource_exhausted("服务繁忙，请稍后重试"))?;
        let _guard = if r.apply {
            Some(
                self.setup_lock
                    .try_lock()
                    .map_err(|_| ConnectError::resource_exhausted("正在配置，请稍后再试"))?,
            )
        } else {
            None
        };
        db::configure(&self.pool, &self.endpoint, r).await
    }
}
