use super::{events, summary};
use crate::{db, db::Database, db::TextRow, library, mymedia::v1::ServicesRequest, services};
use connectrpc::ErrorCode;
use diesel::sql_query;
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::time::timeout;

static REPORT: Semaphore = Semaphore::const_new(1);
static STORAGE: Semaphore = Semaphore::const_new(1);

pub(crate) async fn storage() -> Value {
    let Ok(permit) = STORAGE.try_acquire() else {
        return Value::Null;
    };
    let scan = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let path = CString::new(db::data().as_os_str().as_bytes()).ok()?;
        let mut space = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: path is NUL terminated. statvfs initializes the output on success.
        let disk = unsafe {
            if libc::statvfs(path.as_ptr(), space.as_mut_ptr()) != 0 {
                return None;
            }
            space.assume_init()
        };
        let block = u128::from(disk.f_frsize);
        Some(
            json!({"total":u128::from(disk.f_blocks)*block,"free":u128::from(disk.f_bavail)*block}),
        )
    });
    timeout(Duration::from_secs(2), scan)
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
        .unwrap_or_default()
}

async fn directories(pool: &db::Db) -> db::Result<Vec<String>> {
    let rows = sql_query(
        "SELECT DISTINCT unnest(roots) data FROM mymedia.library WHERE NOT retired ORDER BY data",
    )
    .load::<TextRow>(&mut db::connection(pool).await?)
    .await
    .map_err(db::offline)?;
    let mut checks = Vec::new();
    for row in rows {
        match timeout(
            Duration::from_secs(2),
            library::check_paths(vec![row.data.clone()]),
        )
        .await
        {
            Ok(Ok(records)) => checks.extend(records),
            Ok(Err(_)) => checks.push(format!("{} · 不可读或路径无效", row.data)),
            Err(_) => {
                checks.push(format!("{} · 检测超时，未检查其余目录", row.data));
                break;
            }
        }
    }
    Ok(checks)
}

async fn providers(pool: &db::Db) -> db::Result<Vec<Value>> {
    let config = services::handle(
        pool,
        ServicesRequest {
            action: "list".into(),
            ..Default::default()
        },
    )
    .await?;
    let mut checks = Vec::new();
    for svc in config.services {
        let started = Instant::now();
        let check = ServicesRequest {
            action: "test".into(),
            provider: svc.provider.clone(),
            endpoint: svc.endpoint,
            username: svc.username,
            ..Default::default()
        };
        let result = timeout(Duration::from_secs(6), services::handle(pool, check)).await;
        let (ok, timed_out, message) = match result {
            Ok(Ok(_)) => (true, false, "连接成功"),
            Ok(Err(error)) if error.code != ErrorCode::DeadlineExceeded => {
                (false, false, "连接失败")
            }
            _ => (false, true, "检测超时"),
        };
        checks.push(json!({
            "provider":svc.provider, "ok":ok, "timedOut":timed_out,
            "ms":started.elapsed().as_millis()
        }));
        if let Ok(mut c) = db::connection(pool).await {
            let _ = sql_query(
                "INSERT INTO mymedia.event_log(category,subject,message,warning)
                VALUES('network',gen_random_uuid(),$1,$2)",
            )
            .bind::<diesel::sql_types::Text, _>(format!("{} {}", svc.provider, message))
            .bind::<diesel::sql_types::Bool, _>(!ok)
            .execute(&mut c)
            .await;
        }
    }
    Ok(checks)
}

pub(crate) async fn generate(database: &Database, budget: &mymedia_core::Budget) -> Option<Value> {
    let _guard = REPORT.try_acquire().ok()?;
    let start = Instant::now();
    let (status, _) = database.probe(budget).await;
    let mut report = json!({"generated":chrono::Utc::now().to_rfc3339(),"database":status,
        "databaseMs":start.elapsed().as_millis(),"version":env!("CARGO_PKG_VERSION")});
    if status != "connected" {
        return Some(report);
    }
    let pool = database.configured()?;
    let (roots, services) = tokio::join!(directories(pool), providers(pool));
    report["directories"] = json!(roots.ok());
    report["services"] = json!(services.ok());
    if let Ok(mut c) = db::connection(pool).await {
        report["summary"] = summary(&mut c).await.unwrap_or_default();
        report["logs"] = events::read(&mut c, &events::Search::default())
            .await
            .unwrap_or_default();
    }
    Some(report)
}
