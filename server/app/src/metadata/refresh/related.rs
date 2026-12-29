//! Supply matching library rows and the exact cached guide entry to the provider.
use super::host::Library;
use crate::infrastructure::db::{self, ValueRow};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use metadata_providers::refresh::{Job, Related};
use serde_json::Value;

impl Library<'_> {
    pub(super) async fn related_rows(
        &self,
        job: &Job,
        provider: &str,
        id: &str,
    ) -> Option<Related> {
        let mut conn = db::connection(self.pool).await.ok()?;
        let mut rows = sql_query(
            "SELECT id,series,year,season,locked FROM mymedia.catalog_item
             WHERE library_id=$1::uuid AND provider=$2 AND external_id=$3
               AND NOT removed AND NOT held AND missing_since IS NULL AND problem=''
               AND episode<>'' AND meta_automatic AND claim IS DISTINCT FROM $4::uuid
               AND coalesce(meta_group_id,'')=$5 AND ($2<>'bangumi' OR season=$6)
               AND coalesce(meta_media_type,'tv')='tv'
             ORDER BY (season=$6) DESC,refreshed_at DESC NULLS LAST,id LIMIT 6",
        )
        .bind::<Text, _>(&job.library_id)
        .bind::<Text, _>(provider)
        .bind::<Text, _>(id)
        .bind::<Text, _>(self.claim)
        .bind::<Text, _>(job.fields["groupId"].as_str().unwrap_or(""))
        .bind::<Text, _>(&job.season)
        .load::<ValueRow>(&mut conn)
        .await
        .ok()?;
        db::catalog::load(&mut conn, &mut rows).await.ok()?;
        let mapping = if provider == "bangumi" {
            job.season.as_str()
        } else {
            job.fields["groupId"].as_str().unwrap_or("")
        };
        let guide = sql_query(
            r#"SELECT air::text AS "episodeAirDate",title AS "episodeTitle",summary AS "episodeSummary"
               FROM mymedia.guide_episode WHERE provider=$1 AND external_id=$2 AND language=$3
                 AND mapping=$4 AND season::text=$5 AND episode::text=$6 LIMIT 2"#,
        )
        .bind::<Text,_>(provider)
        .bind::<Text,_>(id)
        .bind::<Text,_>(&job.language)
        .bind::<Text,_>(mapping)
        .bind::<Text,_>(&job.season)
        .bind::<Text,_>(&job.episode)
        .load::<ValueRow>(&mut conn)
        .await.ok()?;
        Some(Related {
            siblings: rows.into_iter().map(|row| row.data).collect(),
            guide: if guide.len() == 1 {
                guide.into_iter().next()?.data
            } else {
                Value::Null
            },
        })
    }
}
