use crate::{
    db::{Conn, Result, invalid, offline},
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Policy {
    kind: String,
    slots: i32,
    cooldown: i32,
    revision: i64,
}

pub(crate) async fn dashboard(c: &mut Conn, change: Option<Policy>) -> Result<Value> {
    if let Some(policy) = change {
        if !(0..=1).contains(&policy.slots) || !(0..=3600).contains(&policy.cooldown) {
            return Err(invalid("无效的资源限制"));
        }
        let changed=sql_query("UPDATE mymedia.work_limit SET slots=$2,cooldown=$3,revision=revision+1 WHERE kind=$1 AND revision=$4")
          .bind::<Text,_>(policy.kind).bind::<Integer,_>(policy.slots)
          .bind::<Integer,_>(policy.cooldown).bind::<BigInt,_>(policy.revision)
          .execute(c).await.map_err(offline)?;
        if changed != 1 {
            return Err(invalid("配置已变更，请刷新"));
        }
    }
    let row = sql_query(include_str!("dashboard.sql"))
        .get_result::<Data>(c)
        .await
        .map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}
