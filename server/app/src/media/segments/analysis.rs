use crate::infrastructure::db::{self, Result, invalid, offline};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Text},
};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
pub(super) async fn enqueue(c: &mut db::Conn, id: &str, revision: i64) -> Result<Value> {
    queue(c, id, revision, false).await
}

pub(crate) async fn queue(
    c: &mut db::Conn,
    id: &str,
    revision: i64,
    automatic: bool,
) -> Result<Value> {
    let n = sql_query(include_str!("enqueue.sql"))
        .bind::<Text, _>(id)
        .bind::<BigInt, _>(revision)
        .bind::<Bool, _>(automatic)
        .execute(c)
        .await
        .map_err(offline)?;
    if n == 0 && !automatic {
        return Err(invalid(
            "需要本季至少两集可用文件，请检查是否已排队或文件已变化",
        ));
    }
    Ok(json!({"applied":n,"skipped":0}))
}
