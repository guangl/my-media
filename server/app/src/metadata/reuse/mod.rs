// Never keep request text or credentials in cache keys.
use crate::infrastructure::db;
use crate::infrastructure::db::ValueRow;
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl};
use metadata_providers::reuse::Recent;
pub(super) use metadata_providers::reuse::digest;
use serde_json::Value;
use std::sync::LazyLock;

pub(super) async fn recent<E>(
    key: blake3::Hash,
    fetch: impl Future<Output = Result<Option<String>, E>>,
) -> Result<Option<String>, E> {
    static OWNER: LazyLock<Recent> = LazyLock::new(Recent::default);
    OWNER.recent(key, fetch).await
}

pub(super) async fn read(pool: &db::Db, key: blake3::Hash) -> Option<Value> {
    let rows = sql_query(
        "SELECT p.* FROM mymedia.metadata_response r JOIN mymedia.metadata_response_property p USING(digest)
        WHERE r.digest=$1 AND r.expires>now() ORDER BY p.ordinal",
    ).bind::<Text,_>(key.to_hex().to_string()).load::<ValueRow>(&mut *db::connection(pool).await.ok()?).await.ok()?;
    if rows.is_empty() {
        return None;
    }
    let mut result = Value::Null;
    db::restore(&mut result, ValueRow::list(rows)).ok()?;
    Some(result)
}

pub(super) async fn write(pool: &db::Db, key: blake3::Hash, value: &Value) {
    if !(value.is_object() || value.is_array()) || value.to_string().len() > 512 * 1024 {
        return;
    }
    let Ok(mut conn) = db::connection(pool).await else {
        return;
    };
    let digest = key.to_hex().to_string();
    let mut rows = vec![];
    db::document(&mut rows, &[Value::String(digest.clone())], value);
    let _=conn.transaction::<_,diesel::result::Error,_>(async |c|{
        sql_query("WITH expired AS (
            DELETE FROM mymedia.metadata_response WHERE digest IN
            (SELECT digest FROM mymedia.metadata_response WHERE expires<=now() AND digest<>$1 ORDER BY expires LIMIT 32))
            INSERT INTO mymedia.metadata_response(digest,expires) VALUES($1,now()+interval '12 hours')
            ON CONFLICT(digest) DO UPDATE SET expires=excluded.expires")
            .bind::<Text,_>(&digest).execute(c).await?;
        sql_query("DELETE FROM mymedia.metadata_response_property WHERE digest=$1").bind::<Text,_>(&digest).execute(c).await?;
        db::insert(c,"INSERT INTO mymedia.metadata_response_property(digest,ordinal,path,kind,string_value,number_value,boolean_value)",&["text","integer","text[]","text","text","numeric","boolean"],&rows).await
    }).await;
}
