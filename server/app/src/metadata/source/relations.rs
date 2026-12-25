use super::{Source, fail, first};
use crate::{
    db::TextRow,
    db::{self, Result, offline},
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::BTreeMap;

impl Source {
    pub(in crate::metadata) async fn relations(&self, pool: &db::Db, id: &str) -> Result<()> {
        if self.name != "bangumi" {
            return Ok(());
        }
        let fresh=sql_query("SELECT EXISTS(SELECT FROM mymedia.bangumi_relations WHERE subject=$1 AND updated>now()-interval '12 hours')::text data")
            .bind::<Text,_>(id).get_result::<TextRow>(&mut db::connection(pool).await?).await.map_err(offline)?;
        if fresh.data == "true" {
            return Ok(());
        }
        let response = self
            .shared(self.get(&format!("/subjects/{id}/subjects")))
            .await?;
        let mut entries = BTreeMap::new();
        for row in response.as_array().ok_or_else(fail)? {
            let Some(key) = row["id"].as_u64().filter(|n| *n > 0) else {
                continue;
            };
            if row["type"] != 2 || key.to_string() == id {
                continue;
            }
            let title: String = first(row, &["name_cn", "name"]).chars().take(200).collect();
            let relation = match row["relation"].as_str() {
                Some("前传" | "前傳") => "前传",
                Some("续集" | "续作" | "續集" | "后传" | "後傳") => "续作",
                Some("外传" | "外傳" | "番外篇" | "衍生") => "外传",
                Some("剧场版" | "劇場版" | "电影版") => "剧场版",
                Some("OVA" | "OAD" | "特别篇" | "特別篇") => {
                    row["relation"].as_str().unwrap_or_default()
                }
                _ if title.contains("劇場版") || title.contains("剧场版") => "剧场版",
                _ => continue,
            };
            if !title.is_empty() {
                entries.insert(
                    key,
                    json!({"id":key.to_string(),"relation":relation,"title":title}),
                );
            }
        }
        let rows = Value::Array(entries.into_values().collect());
        sql_query(
            "INSERT INTO mymedia.bangumi_relations(subject,entries) VALUES($1,$2::jsonb)
 ON CONFLICT(subject) DO UPDATE SET entries=excluded.entries,updated=now()",
        )
        .bind::<Text, _>(id)
        .bind::<Text, _>(rows.to_string())
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        Ok(())
    }
}
