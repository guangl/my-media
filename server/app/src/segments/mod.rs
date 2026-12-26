use crate::{
    db::TextRow,
    db::uuid,
    db::{self, Result, invalid, offline},
};
use diesel::{
    sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::RunQueryDsl;
use edit::mode;
pub(crate) use edit::{Request, write};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

mod edit;

pub(crate) mod analysis;
mod community;
pub(crate) mod fingerprint;
#[cfg(test)]
mod tests;

#[derive(Serialize, Deserialize, Clone)]
struct Mark {
    start: f64,
    end: f64,
    locked: bool,
    source: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    manual_only: bool,
}
type Marks = BTreeMap<String, Mark>;

fn valid_range(start: f64, end: f64, duration: f64) -> bool {
    start >= 0. && start < end && end <= duration && end - start < duration
}

pub(crate) fn chapters(info: &Value, duration: f64) -> Option<Value> {
    let mut seen = HashSet::new();
    let mut found = Marks::new();
    let origin = info["format"]["start_time"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or_default();
    for ch in info["chapters"].as_array()? {
        let kind = match ch["tags"]["title"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_lowercase()
            .as_str()
        {
            "opening" | "op" | "片头" | "片頭" | "片头曲" | "オープニング" => "op",
            "ending" | "ed" | "片尾" | "片尾曲" | "エンディング" => "ed",
            "recap" | "previously" | "前情回顾" | "前情回顧" | "あらすじ" => "recap",
            "preview" | "next episode preview" | "下集预告" | "下集預告" | "次回予告" => {
                "preview"
            }
            _ => continue,
        };
        if !seen.insert(kind) {
            found.remove(kind);
            continue;
        }
        let point = |k: &str| ch[k].as_str()?.parse::<f64>().ok().map(|t| t - origin);
        let (Some(start), Some(end)) = (point("start_time"), point("end_time")) else {
            continue;
        };
        if valid_range(start, end, duration) && end - start <= 300. {
            found.insert(
                kind.into(),
                Mark {
                    start,
                    end,
                    locked: false,
                    source: "chapter".into(),
                    manual_only: false,
                },
            );
        }
    }
    (!found.is_empty()).then(|| json!(found))
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    version: String,
    revision: i64,
    duration: f64,
    episode: String,
    analysis: Option<Value>,
    #[serde(default)]
    identity: community::Identity,
    #[serde(skip)]
    online: community::Results,
    series: String,
    season: String,
    detected: Marks,
    edits: BTreeMap<String, Option<Mark>>,
    opening: String,
    ending: String,
    generation: i64,
}

impl Entry {
    fn effective(&self) -> Marks {
        let mut marks = self.detected.clone();
        for (key, v) in &self.edits {
            if let Some(mark) = v {
                marks.insert(key.clone(), mark.clone());
            } else {
                marks.remove(key);
            }
        }
        marks
    }
    fn report(&self) -> Value {
        let mut segments = Vec::new();
        let mut marks = self.effective();
        // Only long, continuous music matches are eligible. Never overwrite
        // chapters, explicit deletions, edits, or locked ranges.
        if let Some(data) = &self.analysis
            && data["status"] == "done"
            && let Some(candidates) = data["candidates"].as_array()
        {
            for candidate in candidates {
                if let (Some(kind @ ("recap" | "preview")), Some(start), Some(end)) = (
                    candidate["kind"].as_str(),
                    candidate["start"].as_f64(),
                    candidate["end"].as_f64(),
                ) {
                    if valid_range(start, end, self.duration)
                        && !self.edits.contains_key(kind)
                        && !marks.values().any(|m| start < m.end && end > m.start)
                    {
                        marks.entry(kind.into()).or_insert(Mark {
                            start,
                            end,
                            source: "fingerprint".into(),
                            locked: false,
                            manual_only: true,
                        });
                    }
                    continue;
                }
                let (Some(kind @ ("op" | "ed")), Some(start), Some(end)) = (
                    candidate["kind"].as_str(),
                    candidate["start"].as_f64(),
                    candidate["end"].as_f64(),
                ) else {
                    continue;
                };
                let subtitle = candidate["source"] == "subtitle";
                let minimum = if subtitle { 60. } else { 70. };
                if candidate["theme"] != true
                    || candidate["manualOnly"] == true
                    || self.edits.contains_key(kind)
                    || !(minimum..=151.0).contains(&(end - start))
                    || !valid_range(start, end, self.duration)
                {
                    continue;
                }
                marks.entry(kind.into()).or_insert(Mark {
                    // Leave a margin at story boundaries for imprecise matches.
                    start: if subtitle { start } else { start + 2. },
                    end: if subtitle {
                        end
                    } else if kind == "op" || self.duration - end > 1. {
                        end - 2.
                    } else {
                        end
                    },
                    source: if subtitle { "subtitle" } else { "fingerprint" }.into(),
                    locked: false,
                    manual_only: candidate["bounded"] != true,
                });
            }
        }
        self.online.merge(self, &mut marks);
        // Apply this guard after community enrichment, without changing explicit edits.
        if !self.edits.contains_key("ed")
            && let Some(ed) = marks.get_mut("ed")
        {
            if let Some(boundary) = self
                .analysis
                .as_ref()
                .filter(|v| v["status"] == "done")
                .and_then(|v| v["candidates"].as_array())
                .and_then(|items| items.iter().find(|v| v["kind"] == "ed"))
                .and_then(|v| v["protectedFrom"].as_f64())
                && boundary > ed.start + 2.
                && boundary < ed.end
            {
                ed.end = boundary - 2.;
            }
            if self.duration - ed.end < 1. {
                ed.manual_only = true;
            }
        }
        for (kind, m) in &marks {
            let mode = match kind.as_str() {
                "op" => &self.opening,
                "ed" => &self.ending,
                _ => "manual",
            };
            let conflict = marks
                .iter()
                .any(|(k, n)| k != kind && m.start < n.end && n.start < m.end);
            let action = match mode {
                "off" => "off",
                "first" if self.episode.parse::<u32>().unwrap_or_default() <= 1 => "off",
                "manual" => "manual",
                _ if conflict
                    || m.manual_only
                    || m.source == "external"
                    || (m.source == "chapter" && kind == "ed" && m.end >= self.duration - 0.1) =>
                {
                    "manual"
                }
                _ => "auto",
            };
            segments.push(json!({"kind":kind,"start":m.start,"end":m.end,"source":m.source,"locked":m.locked,"action":action}));
        }
        segments.sort_by(|a, b| {
            a["start"]
                .as_f64()
                .partial_cmp(&b["start"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        json!({"analysis":self.analysis,"series":self.series,"season":self.season,"episode":self.episode,"generation":self.generation,"revision":self.revision,"duration":self.duration,"opening":self.opening,"ending":self.ending,"segments":segments})
    }
}
async fn load(c: &mut db::Conn, id: &str, season: bool) -> Result<Vec<Entry>> {
    if !uuid(id) {
        return Err(invalid("请选择剧集"));
    }
    let rows = sql_query(include_str!("load.sql"))
        .bind::<Text, _>(id)
        .bind::<Bool, _>(season)
        .load::<TextRow>(c)
        .await
        .map_err(offline)?;
    if rows.is_empty() {
        return Err(invalid("请选择有作品名称的剧集"));
    }
    rows.into_iter()
        .map(|r| serde_json::from_str(&r.data).map_err(offline))
        .collect()
}
pub(crate) async fn read(mut c: db::Conn, id: &str) -> Result<Value> {
    let mut entry = load(&mut c, id, false).await?.remove(0);
    drop(c);
    entry.online = tokio::time::timeout(
        std::time::Duration::from_millis(3500),
        community::lookup(&entry),
    )
    .await
    .unwrap_or_default();
    Ok(entry.report())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Defaults {
    opening: String,
    ending: String,
}

pub(crate) async fn defaults(c: &mut db::Conn, update: Option<Defaults>) -> Result<Value> {
    let row = if let Some(policy) = update {
        if !mode(&policy.opening) || !mode(&policy.ending) {
            return Err(invalid("无效的跳过模式"));
        }
        sql_query("UPDATE mymedia.settings SET opening=$1, ending=$2 WHERE singleton
            RETURNING json_build_object('opening',opening,'ending',ending)::text data")
            .bind::<Text,_>(policy.opening).bind::<Text,_>(policy.ending)
            .get_result::<TextRow>(c).await
    } else {
        sql_query("SELECT json_build_object('opening',opening,'ending',ending)::text data FROM mymedia.settings WHERE singleton")
            .get_result::<TextRow>(c).await
    }.map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}
