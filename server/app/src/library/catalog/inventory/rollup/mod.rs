use crate::infrastructure::db::{self, ValueRow, offline, projection};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
pub(crate) use metadata_core::inventory::View;
use metadata_core::inventory::{self, File};
use serde::de::DeserializeOwned;
use serde_json::Value;

fn decode<T: DeserializeOwned>(rows: Vec<ValueRow>) -> db::Result<Vec<T>> {
    rows.into_iter()
        .map(|r| serde_json::from_value(r.data).map_err(offline))
        .collect()
}
pub(crate) async fn files(c: &mut AsyncPgConnection, lib: &str) -> db::Result<Vec<File>> {
    decode(
        sql_query(projection::render(include_str!("files.sql")))
            .bind::<Text, _>(lib)
            .load(c)
            .await
            .map_err(offline)?,
    )
}
pub(super) async fn read(c: &mut AsyncPgConnection, lib: &str, view: View) -> db::Result<Value> {
    let files = files(c, lib).await?;
    compute(c, lib, &files, view).await
}
pub(crate) async fn count_gaps(
    c: &mut AsyncPgConnection,
    lib: &str,
    files: &[File],
) -> db::Result<usize> {
    serde_json::from_value(compute(c, lib, files, View::Count).await?).map_err(offline)
}
async fn compute(
    c: &mut AsyncPgConnection,
    lib: &str,
    files: &[File],
    view: View,
) -> db::Result<Value> {
    let edits=sql_query("SELECT series,year,season,episode,action FROM mymedia.episode_override WHERE library_id=$1::uuid")
        .bind::<Text,_>(lib).load(c).await.map_err(offline)?;
    let providers: Vec<_> = files
        .iter()
        .filter(|f| f.has_source())
        .map(|f| &f.external_id)
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    let guides = if providers.is_empty() {
        vec![]
    } else {
        sql_query("SELECT provider,external_id,mapping,season,episode,air::text,title,summary,updated::text
        FROM mymedia.guide JOIN mymedia.guide_episode USING(provider,external_id,language,mapping)
        WHERE language=(SELECT language FROM mymedia.library WHERE id=$1::uuid) AND external_id=ANY($2)
        AND season IS NOT NULL AND episode IS NOT NULL ORDER BY provider,external_id,mapping,position")
        .bind::<Text,_>(lib).bind::<diesel::sql_types::Array<Text>,_>(providers).load::<ValueRow>(c).await.map_err(offline)?
    };
    let relations = if matches!(view, View::Full) {
        sql_query(projection::render(include_str!("../report.sql")))
            .bind::<Text, _>(lib)
            .load(c)
            .await
            .map_err(offline)?
    } else {
        vec![]
    };
    Ok(inventory::reconcile(
        files,
        decode(edits)?,
        decode(guides)?,
        decode(relations)?,
        view,
        &inventory::today(),
    ))
}
