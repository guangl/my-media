use crate::db::{self, Result, invalid, offline};
use crate::mymedia::v1::{CandidatesRequest, CandidatesResponse};
use diesel::sql_types::Text;
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;
pub(crate) use provider::tmdb_auth;
pub use provider::{provider, valid_id};
pub use refresh::worker;
use serde_json::Value;
use source::Source;

pub(crate) mod characters;
pub(crate) mod harvest;
pub(crate) mod people;
mod provider;
mod refresh;
mod source;

#[derive(QueryableByName)]
struct Data {
    #[diesel(sql_type=Text)]
    data: String,
}

fn string(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().into(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn kind(category: &str, season: &str, requested: &str) -> String {
    if matches!(requested, "movie" | "tv") {
        return requested.into();
    }
    if category == "movie" || category == "documentary" && season.is_empty() {
        "movie".into()
    } else {
        "tv".into()
    }
}

pub async fn search(pool: &db::Db, r: CandidatesRequest) -> Result<CandidatesResponse> {
    if r.title.trim().is_empty()
        || r.title.len() > 256
        || (!r.year.is_empty() && (r.year.len() != 4 || r.year.parse::<u16>().is_err()))
    {
        return Err(invalid("请输入名称及可选的四位年份"));
    }
    let row=sql_query("SELECT json_build_array(language,kind)::text AS data FROM mymedia.library WHERE id=$1::uuid").bind::<Text,_>(r.library_id).get_result::<Data>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let [lang, category]: [String; 2] = serde_json::from_str(&row.data).map_err(offline)?;
    let src = Source::load(pool, &r.provider, &lang, kind(&category, "", &r.media_type)).await?;
    Ok(CandidatesResponse {
        matches: src.lookup(pool, r.title.trim(), &r.year).await?,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests;
