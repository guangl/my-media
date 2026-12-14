use super::{Source, fail, fetch, first};
use crate::db::{self, Result, offline};
use crate::viewing::Data;
use chrono::NaiveDate;
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::time::Duration;

fn add(rows: &mut Vec<Value>, season: u64, number: u64, ep: &Value) {
    if number == 0 || number > 65535 || season > 65535 {
        return;
    }
    let air = first(ep, &["air_date", "airdate"]);
    let date = NaiveDate::parse_from_str(&air, "%Y-%m-%d")
        .ok()
        .filter(|d| d.to_string() == air && air.as_str() > "0000-12-31")
        .map(|d| d.to_string());
    let title: String = first(ep, &["name_cn", "name"]).chars().take(200).collect();
    let summary: String = first(ep, &["overview", "desc", "summary"])
        .chars()
        .take(1000)
        .collect();
    rows.push(json!({"season":season,"episode":number,"air":date,"title":title,"summary":summary}));
}

impl Source {
    pub(in crate::metadata) async fn guide(
        &self,
        pool: &db::Db,
        id: &str,
        season: &str,
        group: &str,
        detail: &Value,
    ) -> Result<()> {
        if self.kind != "tv"
            || season.is_empty()
            || !matches!(self.name.as_str(), "tmdb" | "tvmaze" | "bangumi")
        {
            return Ok(());
        }
        let mapping = if self.name == "bangumi" {
            season
        } else {
            group
        };
        let current=sql_query("SELECT EXISTS(SELECT 1 FROM mymedia.guide WHERE provider=$1 AND external_id=$2 AND language=$3 AND mapping=$4 AND updated>now()-interval '12 hours')::text AS data")
        .bind::<Text,_>(&self.name).bind::<Text,_>(id).bind::<Text,_>(&self.lang).bind::<Text,_>(mapping)
        .get_result::<Data>(&mut db::connection(pool).await?).await.map_err(offline)?;
        if current.data == "true" {
            return Ok(());
        }
        let entries = tokio::time::timeout(
            Duration::from_secs(24),
            self.schedule(id, season, group, detail),
        )
        .await
        .map_err(|_| fail())??;
        if entries.is_empty() || entries.len() > 10000 {
            return Ok(());
        }
        sql_query("INSERT INTO mymedia.guide(provider,external_id,language,mapping,entries) VALUES($1,$2,$3,$4,$5::jsonb)
      ON CONFLICT(provider,external_id,language,mapping) DO UPDATE SET updated=now(),entries=excluded.entries")
        .bind::<Text,_>(&self.name).bind::<Text,_>(id).bind::<Text,_>(&self.lang).bind::<Text,_>(mapping)
        .bind::<Text,_>(Value::Array(entries).to_string()).execute(&mut db::connection(pool).await?).await.map_err(offline)?;
        Ok(())
    }

    async fn schedule(
        &self,
        id: &str,
        season: &str,
        group: &str,
        detail: &Value,
    ) -> Result<Vec<Value>> {
        let mut rows = vec![];
        match self.name.as_str() {
            "tmdb" if !group.is_empty() => {
                for g in detail["_groups"].as_array().into_iter().flatten() {
                    let Some(s) = g["order"].as_u64() else {
                        continue;
                    };
                    for ep in g["episodes"].as_array().into_iter().flatten() {
                        if let Some(e) = ep["order"].as_u64() {
                            add(&mut rows, s, e.saturating_add(1), ep)
                        }
                    }
                }
            }
            "tmdb" => {
                for entry in detail["_seasons"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(100)
                {
                    let Some(s) = entry["season_number"].as_u64() else {
                        continue;
                    };
                    let data = fetch(self.get(&format!("/tv/{id}/season/{s}"))).await?;
                    for ep in data["episodes"].as_array().ok_or_else(fail)? {
                        if let Some(e) = ep["episode_number"].as_u64() {
                            add(&mut rows, s, e, ep)
                        }
                    }
                }
            }
            "bangumi" => {
                let s = season.parse::<u64>().map_err(|_| fail())?;
                for kind in [0, 1] {
                    for offset in (0..10000).step_by(100) {
                        let page = fetch(self.get(&format!(
                            "/episodes?subject_id={id}&type={kind}&limit=100&offset={offset}"
                        )))
                        .await?;
                        let data = page["data"].as_array().ok_or_else(fail)?;
                        for ep in data {
                            if let Some(e) = ep["sort"].as_f64().filter(|e| e.fract() == 0.) {
                                add(&mut rows, if kind == 1 { 0 } else { s }, e as u64, ep)
                            }
                        }
                        if data.len() < 100
                            || page["total"].as_u64().is_some_and(|n| offset + 100 >= n)
                        {
                            break;
                        }
                    }
                }
            }
            _ => {
                let data = fetch(self.get(&format!("/shows/{id}/episodes?specials=1"))).await?;
                for ep in data.as_array().ok_or_else(fail)? {
                    if let (Some(s), Some(e)) = (ep["season"].as_u64(), ep["number"].as_u64()) {
                        add(&mut rows, s, e, ep)
                    }
                }
            }
        }
        Ok(rows)
    }
}
