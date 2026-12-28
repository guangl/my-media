use super::Source;
use crate::infrastructure::db::{self, Result, TextRow, offline};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde_json::{Value, json};

impl Source {
    pub(in crate::metadata) async fn guide(
        &self,
        pool: &db::Db,
        id: &str,
        season: &str,
        group: &str,
        detail: &Value,
    ) -> Result<()> {
        let Some(mapping) = self.guide_mapping(season, group) else {
            return Ok(());
        };
        let current = sql_query(
            "SELECT EXISTS(
                SELECT 1 FROM mymedia.guide
                WHERE provider=$1 AND external_id=$2 AND language=$3 AND mapping=$4
                  AND updated>now()-interval '12 hours'
            )::text AS data",
        )
        .bind::<Text, _>(&self.name)
        .bind::<Text, _>(id)
        .bind::<Text, _>(&self.lang)
        .bind::<Text, _>(mapping)
        .get_result::<TextRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
        if current.data == "true" {
            return Ok(());
        }
        let entries = self.schedule(id, season, group, detail).await?;
        if entries.is_empty() || entries.len() > 10000 {
            return Ok(());
        }
        let entries = entries
            .iter()
            .enumerate()
            .map(|(i, v)| {
                json!([
                    self.name,
                    id,
                    self.lang,
                    mapping,
                    i + 1,
                    v["season"],
                    v["episode"],
                    v["air"]
                        .as_str()
                        .filter(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok()),
                    v["title"],
                    v["summary"]
                ])
            })
            .collect::<Vec<_>>();
        db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |c|{
            sql_query("INSERT INTO mymedia.guide(provider,external_id,language,mapping) VALUES($1,$2,$3,$4)
                ON CONFLICT(provider,external_id,language,mapping) DO UPDATE SET updated=now()")
                .bind::<Text,_>(&self.name).bind::<Text,_>(id).bind::<Text,_>(&self.lang).bind::<Text,_>(mapping).execute(c).await?;
            sql_query("DELETE FROM mymedia.guide_episode WHERE provider=$1 AND external_id=$2 AND language=$3 AND mapping=$4")
                .bind::<Text,_>(&self.name).bind::<Text,_>(id).bind::<Text,_>(&self.lang).bind::<Text,_>(mapping).execute(c).await?;
            db::insert(c,"INSERT INTO mymedia.guide_episode(provider,external_id,language,mapping,position,season,episode,air,title,summary)",&["text","text","text","text","integer","integer","integer","date","text","text"],&entries).await
        }).await.map_err(offline)
    }
}
