// Never keep request text or credentials in cache keys.
use crate::db;
use crate::db::TextRow;
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
pub(super) use metadata_providers::reuse::{api_error, digest, recent};
use serde_json::Value;

pub(super) async fn read(pool: &db::Db, key: blake3::Hash) -> Option<Value> {
    let row = sql_query(
        "SELECT payload AS data FROM mymedia.metadata_response WHERE digest=$1 AND expires>now()",
    )
    .bind::<Text, _>(key.to_hex().to_string())
    .get_result::<TextRow>(&mut db::connection(pool).await.ok()?)
    .await
    .ok()?;
    serde_json::from_str(&row.data).ok()
}

pub(super) async fn write(pool: &db::Db, key: blake3::Hash, value: &Value) {
    let payload = value.to_string();
    if (value.is_object() || value.is_array())
        && payload.len() <= 512 * 1024
        && let Ok(mut conn) = db::connection(pool).await
    {
        let _ = sql_query("WITH expired AS (
            DELETE FROM mymedia.metadata_response WHERE digest IN
            (SELECT digest FROM mymedia.metadata_response WHERE expires<=now() AND digest<>$1 ORDER BY expires LIMIT 32))
            INSERT INTO mymedia.metadata_response(digest,payload,expires) VALUES($1,$2,now()+interval '12 hours')
            ON CONFLICT(digest) DO UPDATE SET payload=excluded.payload,expires=excluded.expires")
            .bind::<Text,_>(key.to_hex().to_string()).bind::<Text,_>(payload).execute(&mut conn).await;
    }
}
