use crate::{
    db::{Conn, Result, invalid, offline},
    *,
};
use chrono::{FixedOffset, Utc};
use diesel::{
    sql_query,
    sql_types::{Array, Bool, Text},
};
use std::str::FromStr;

fn next(expression: &str) -> Result<String> {
    if expression.is_empty() {
        return Ok(String::new());
    }
    let fields: Vec<_> = expression.split_whitespace().collect();
    let bad = || invalid("Cron 需要五段，星期使用 MON–SUN 或 *，按北京时间执行");
    if expression.len() > 120
        || fields.len() != 5
        || fields[4].chars().any(|v| v.is_ascii_digit())
        || fields.iter().any(|v| v.contains("/0"))
    {
        return Err(bad());
    }
    let zone = FixedOffset::east_opt(28800).unwrap();
    let now = Utc::now().with_timezone(&zone);
    cron::Schedule::from_str(&format!("0 {expression}"))
        .map_err(|_| bad())?
        .after(&now)
        .next()
        .map(|t| t.to_rfc3339())
        .ok_or_else(bad)
}
pub async fn update(mut c: Conn, r: UpdateLibraryRequest) -> Result<()> {
    let cron = r.cron.trim();
    let when = next(cron)?;
    let naming = r.naming.trim();
    let mut literal = naming.to_owned();
    for key in ["{title}", "{year}", "{season}", "{episode}", "{quality}"] {
        literal = literal.replace(key, "");
    }
    if naming.len() > 200
        || !naming.contains("{title}")
        || literal.contains(['{', '}', '/', '\\'])
        || literal.chars().any(char::is_control)
    {
        return Err(invalid(
            "命名规则需包含 {title}，仅允许支持的字段和普通文件名字符",
        ));
    }
    let n=sql_query("UPDATE mymedia.library SET cron=$2,next_scan=NULLIF($3,'')::timestamptz,naming=$4,idle_only=$5 WHERE id=$1::uuid")
    .bind::<Text,_>(r.id).bind::<Text,_>(cron).bind::<Text,_>(when).bind::<Text,_>(naming).bind::<Bool,_>(r.idle_only).execute(&mut c).await.map_err(offline)?;
    if n != 1 {
        return Err(invalid("媒体库不存在"));
    }
    Ok(())
}

#[derive(diesel::QueryableByName)]
struct Due {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    cron: String,
}
async fn tick(pool: &db::Db, check: bool) -> Result<()> {
    let due = sql_query("SELECT id::text,cron FROM mymedia.library WHERE next_scan<=now()")
        .load::<Due>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
    for l in due {
        let when = next(&l.cron)?;
        let mut c = db::connection(pool).await?;
        sql_query("WITH due AS (
                UPDATE mymedia.library SET next_scan=$3::timestamptz WHERE id=$1::uuid AND cron=$2 AND next_scan<=now() RETURNING id
            ) INSERT INTO mymedia.scan(library_id,trigger_kind) SELECT id,'cron' FROM due ON CONFLICT DO NOTHING")
            .bind::<Text,_>(&l.id).bind::<Text,_>(&l.cron).bind::<Text,_>(when).execute(&mut c).await.map_err(offline)?;
    }
    if !check {
        return Ok(());
    }
    let libraries = jobs::libraries(db::connection(pool).await?).await?;
    for l in libraries {
        let unavailable = tokio::task::spawn_blocking(move || {
            l.roots
                .into_iter()
                .filter(|p| jobs::check_root(p).is_none())
                .collect::<Vec<_>>()
        })
        .await
        .map_err(offline)?;
        if unavailable == l.unavailable {
            continue;
        }
        let mut c = db::connection(pool).await?;
        sql_query("WITH changed AS (
            UPDATE mymedia.library SET unavailable=$2 WHERE id=$1::uuid AND unavailable=$3 RETURNING id
        ) INSERT INTO mymedia.scan(library_id,trigger_kind)
        SELECT id,'recovery' FROM changed WHERE cardinality($2)=0 AND
          COALESCE((SELECT status FROM mymedia.scan WHERE library_id=changed.id ORDER BY created_at DESC LIMIT 1),'') <> 'cancelled'
        ON CONFLICT DO NOTHING")
        .bind::<Text,_>(l.id).bind::<Array<Text>,_>(unavailable).bind::<Array<Text>,_>(l.unavailable).execute(&mut c).await.map_err(offline)?;
    }
    Ok(())
}
pub async fn monitor(system: Arc<System>) {
    let mut passes = 0;
    loop {
        if let Ok(pool) = system.ready().await {
            if tick(pool, passes % 3 == 0).await.is_err() {
                tracing::warn!("schedule check failed");
            }
            if passes == 0
                && let Ok(mut c) = db::connection(pool).await
                && let Ok(s) = db::settings(&mut c).await
            {
                drop(c);
                if crate::cache::trim(s.cache_gib).await.is_err() {
                    tracing::warn!("cache maintenance failed");
                }
            }
            passes = (passes + 1) % 6;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schedules() {
        assert!(next("30 8 * * MON-FRI").unwrap().ends_with("+08:00"));
        assert!(next("*/15 * * * *").is_ok());
        for invalid in ["a b c d e", "0 25 * * *", "* * * * 0", "*/0 * * * *"] {
            assert!(next(invalid).is_err());
        }
        assert_eq!(next("").unwrap(), "");
    }
}
