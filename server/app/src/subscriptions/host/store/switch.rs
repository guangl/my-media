//! Publish progress in the same transaction as the new revision and receipt.
//! While a rename is pending, old sessions may still add history.
use crate::infrastructure::{
    db::{Conn, ValueRow},
    resources,
};
use diesel::{
    QueryResult,
    result::Error::RollbackTransaction as Invalid,
    sql_query,
    sql_types::{Double, Text},
};
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use serde_json::Value;
use std::path::Path;

pub(super) async fn transition(
    c: &mut Conn,
    old: Option<&Value>,
    state: &Value,
) -> QueryResult<()> {
    let previous = old.and_then(|st| st.get("_switching"));
    let current = state.get("_switching");
    if previous == current {
        return Ok(());
    }
    let intent = previous.or(current).ok_or(Invalid)?;
    let id = intent["itemId"].as_str().ok_or(Invalid)?;
    if current.is_some() {
        // Drain in-flight progress updates before the final comparison.
        c.batch_execute(
            "LOCK TABLE mymedia.play_session, mymedia.resume IN SHARE ROW EXCLUSIVE MODE",
        )
        .await?;
        let row = sql_query("SELECT c.path,c.fingerprint,(SELECT max(position) FROM mymedia.resume WHERE item_id=c.id) AS position,
        (SELECT count(*) FROM mymedia.resume WHERE item_id=c.id) AS count FROM mymedia.catalog_item c
        WHERE id=$1::uuid AND NOT removed AND manual_cut IS NULL FOR UPDATE")
            .bind::<Text,_>(id).get_result::<ValueRow>(c).await?.data;
        if row["path"] != intent["path"]
            || row["fingerprint"] != intent["fingerprint"]
            || row["count"].as_i64().unwrap_or(2) > 1
            || row["position"].as_f64() != intent["position"].as_f64()
            || resources::in_use(Path::new(intent["path"].as_str().ok_or(Invalid)?))
        {
            return Err(diesel::result::Error::NotFound);
        }
        return Ok(());
    }
    let top = state["_revisions"][id].as_array().and_then(|r| r.last());
    let installed =
        top.is_some_and(|rev| rev["tag"] == intent["tag"]) != (intent["restoring"] == true);
    if installed {
        sql_query("UPDATE mymedia.play_session SET superseded=true WHERE item_id=$1::uuid AND NOT superseded")
            .bind::<Text,_>(id).execute(c).await?;
        if let Some(pos) = intent["mapped"].as_f64() {
            sql_query(
                "UPDATE mymedia.resume SET position=$2 WHERE item_id=$1::uuid AND position=$3",
            )
            .bind::<Text, _>(id)
            .bind::<Double, _>(pos)
            .bind::<Double, _>(intent["position"].as_f64().ok_or(Invalid)?)
            .execute(c)
            .await?;
        }
    }
    Ok(())
}
