use crate::infrastructure::db::{self, Db, transport, wake::Wake};
use crate::mymedia::v1::ConfigureRequest;
use connectrpc::ConnectError;
use mymedia_core::Budget;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::time::timeout;
use tokio_postgres::{Client, NoTls};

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

    /// A session-scoped advisory lock must never return to the shared pool.
    pub(crate) async fn dedicated(&self) -> db::Result<db::Conn> {
        let url = self
            .endpoint
            .get()
            .ok_or_else(|| db::invalid("尚未配置数据库"))?;
        timeout(Duration::from_secs(5), transport::establish(url))
            .await
            .map_err(db::offline)?
            .map_err(db::offline)
    }

    pub(crate) fn configured(&self) -> Option<&Db> {
        self.pool.get()
    }

    // COPY requires the underlying PostgreSQL protocol. Open this short-lived
    // session only for a new snapshot, leaving all interactive pool slots free.
    pub(crate) async fn copy_connection(&self) -> db::Result<Client> {
        let url = self
            .endpoint
            .get()
            .ok_or_else(|| db::invalid("尚未配置数据库"))?;
        let (client, connection) = timeout(Duration::from_secs(5), async {
            let config = transport::pinned(url).await.map_err(db::offline)?;
            config.connect(NoTls).await.map_err(db::offline)
        })
        .await
        .map_err(db::offline)??;
        tokio::spawn(async move {
            if let Err(error) = connection.await {
                tracing::warn!(%error, "PostgreSQL COPY connection failed");
            }
        });
        Ok(client)
    }

    pub(crate) async fn ready(&self) -> db::Result<&db::Db> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("尚未配置数据库"))?;
        self.checked_connection(pool).await?;
        Ok(pool)
    }
    pub(crate) async fn conn(&self) -> db::Result<db::PooledConn> {
        let pool = self
            .pool
            .get()
            .ok_or_else(|| db::invalid("请先配置数据库"))?;
        self.checked_connection(pool).await
    }

    async fn checked_connection(&self, pool: &db::Db) -> db::Result<db::PooledConn> {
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
        let result = self.probe_settings(pool).await;
        match result {
            Ok(v) => ("connected", v),
            Err(e) if e.code == connectrpc::ErrorCode::FailedPrecondition => ("incompatible", None),
            _ => ("unavailable", None),
        }
    }

    async fn probe_settings(&self, pool: &Db) -> db::Result<Option<db::Settings>> {
        let timeout = Duration::from_secs(3);
        let (mut c, version) = tokio::time::timeout(timeout, async {
            let mut c = db::connection(pool).await?;
            let version = db::inspect(&mut c).await?;
            Ok::<_, ConnectError>((c, version))
        })
        .await
        .map_err(db::offline)??;
        if version == 0 {
            return Ok(None);
        }
        if version < db::CURRENT {
            // Concurrent status reads can wait for a small upgrade. The
            // upgrading connection itself uses the migration's SQL timeout.
            let _guard = tokio::time::timeout(timeout, self.setup_lock.lock())
                .await
                .map_err(db::offline)?;
            db::upgrade_existing(&mut c).await?;
        }
        tokio::time::timeout(timeout, db::settings(&mut c))
            .await
            .map_err(db::offline)?
            .map(Some)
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
