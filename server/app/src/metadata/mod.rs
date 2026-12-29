use crate::infrastructure::db::TupleRow;
use crate::infrastructure::db::{self, Result, invalid, offline};
use crate::infrastructure::services::metadata_endpoint as endpoint;
use crate::mymedia::v1::{CandidatesRequest, CandidatesResponse};
use diesel::sql_query;
use diesel::sql_types::Text;
use diesel_async::RunQueryDsl;
use metadata_providers::fields::string;
use metadata_providers::refresh::kind;
pub(crate) use metadata_providers::refresh::{bangumi_hint, tmdb_hint};
pub(crate) use refresh::prepare;
pub use refresh::worker;

use storage::Source;

pub(crate) mod actresses;
pub(crate) mod artwork;
pub(crate) mod characters;
pub(crate) mod harvest;
pub(crate) mod mapping_sync;
pub(crate) mod people;
mod refresh;
mod reuse;
mod storage;

pub async fn search(pool: &db::Db, r: CandidatesRequest) -> Result<CandidatesResponse> {
    if r.title.trim().is_empty()
        || r.title.len() > 256
        || (!r.year.is_empty() && (r.year.len() != 4 || r.year.parse::<u16>().is_err()))
    {
        return Err(invalid("请输入名称及可选的四位年份"));
    }
    let row = sql_query(
        "SELECT language, kind, provider
         FROM mymedia.library WHERE id=$1::uuid",
    )
    .bind::<Text, _>(r.library_id)
    .get_result::<TupleRow>(&mut *db::connection(pool).await?)
    .await
    .map_err(offline)?;
    let [lang, category, provider]: [String; 3] =
        serde_json::from_value(row.data).map_err(offline)?;
    let src = Source::load(pool, &r.provider, &lang, kind(&category, "", &r.media_type))?;
    Ok(CandidatesResponse {
        matches: src
            .lookup(
                r.title.trim(),
                &r.year,
                metadata_providers::fields::series_search(&category, &provider),
            )
            .await?,
        ..Default::default()
    })
}

#[cfg(test)]
#[path = "../../../tests/app/metadata/tests.rs"]
mod tests;
