use super::Source;
use crate::infrastructure::db::{self, Result, TextRow, offline};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde_json::json;

impl Source {
    pub(in crate::metadata) async fn relations(&self, pool: &db::Db, id: &str) -> Result<()> {
        if !self.has_relations() {
            return Ok(());
        }
        let fresh = sql_query(
            "SELECT EXISTS(
                SELECT 1 FROM mymedia.bangumi_relations
                WHERE subject=$1
                  AND updated>now()-interval '12 hours'
            )::text AS data",
        )
        .bind::<Text, _>(id)
        .get_result::<TextRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
        if fresh.data == "true" {
            return Ok(());
        }
        let rows = self.relation_entries(id).await?;
        let entries = rows
            .as_array()
            .ok_or_else(|| db::invalid("无效的关联作品"))?
            .iter()
            .enumerate()
            .map(|(i, v)| json!([id, i + 1, v["id"], v["title"], v["relation"]]))
            .collect::<Vec<_>>();
        db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |c|{
            sql_query("INSERT INTO mymedia.bangumi_relations(subject) VALUES($1) ON CONFLICT(subject) DO UPDATE SET updated=now()")
                .bind::<Text,_>(id).execute(c).await?;
            sql_query("DELETE FROM mymedia.anime_relation WHERE subject=$1")
                .bind::<Text,_>(id).execute(c).await?;
            db::insert(c,"INSERT INTO mymedia.anime_relation(subject,position,id,title,relation)",&["text","integer","text","text","text"],&entries).await
        }).await.map_err(offline)
    }
}
