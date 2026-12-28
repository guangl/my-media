use crate::{
    infrastructure::db::ValueRow,
    infrastructure::db::uuid,
    infrastructure::db::{self, Result, invalid, offline},
};
use diesel::{
    sql_query,
    sql_types::{Array, Bool, Text},
};
use diesel_async::RunQueryDsl;
use edit::mode;
pub(crate) use edit::{Request, write};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod edit;

pub(crate) mod analysis;
mod community;
pub(crate) mod fingerprint;
#[cfg(test)]
#[path = "../../../../tests/app/media/segments/tests.rs"]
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

#[derive(Deserialize)]
struct Entry {
    id: String,
    version: String,
    revision: i64,
    duration: f64,
    episode: String,
    analysis: Option<Value>,
    #[serde(flatten)]
    identity: community::Identity,
    #[serde(skip)]
    online: community::Results,
    series: String,
    season: String,
    detected: Marks,
    #[serde(default)]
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
        community::apply(self, &mut marks);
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
    // Read all three lists from one snapshot, without multiplying candidates by edits.
    let (rows, candidates, edits) = c.build_transaction().read_only().repeatable_read()
        .run::<_,diesel::result::Error,_>(async |c| {
            let mut rows=sql_query(crate::infrastructure::db::projection::render(include_str!("load.sql"))).bind::<Text,_>(id).bind::<Bool,_>(season)
                .load::<ValueRow>(c).await?;
            let ids=rows.iter().filter_map(|r|r.data["id"].as_str()).collect::<Vec<_>>();
            let marks=db::catalog::children(c,"SELECT item_id,kind,starts AS start,ends AS \"end\",source,locked FROM mymedia.detected_segment WHERE item_id=ANY($1::uuid[])",&ids).await?;
            let candidates=sql_query("SELECT v.item_id,v.kind,v.starts AS start,v.ends AS end,v.theme,v.bounded,
                v.manual_only AS \"manualOnly\",v.protected_from AS \"protectedFrom\",v.reference,
                v.reference_version AS \"referenceVersion\",v.reference_episode AS \"referenceEpisode\"
                FROM mymedia.segment_candidate v JOIN mymedia.catalog_item c ON c.id=v.item_id
                WHERE v.item_id=ANY($1::text[]::uuid[]) AND (v.reference IS NULL OR EXISTS (
                    SELECT FROM mymedia.catalog_item ref WHERE ref.id=v.reference AND ref.fingerprint=v.reference_version
                    AND NOT ref.removed AND ref.library_id=c.library_id AND ref.series=c.series AND ref.season=c.season
                    AND ref.year=c.year AND ref.episode=v.reference_episode))
                ORDER BY v.item_id,v.position").bind::<Array<Text>,_>(&ids).load::<ValueRow>(c).await?;
            let edits=sql_query("SELECT m.item_id,m.kind,m.suppressed,m.starts AS start,m.ends AS end,m.locked,m.source,coalesce(m.manual_only,false) AS manual_only
                FROM mymedia.skip_mark m JOIN mymedia.catalog_item c ON c.id=m.item_id AND c.fingerprint=m.version
                WHERE m.item_id=ANY($1::text[]::uuid[])").bind::<Array<Text>,_>(&ids).load::<ValueRow>(c).await?;
            for mut mark in marks{
                if let Some(row)=rows.iter_mut().find(|r|r.data["id"]==mark["item_id"]){
                    let map=mark.as_object_mut().unwrap();
                    map.remove("item_id");
                    let kind=map.remove("kind").unwrap();
                    map.retain(|_,v|!v.is_null());
                    row.data["detected"][kind.as_str().unwrap()]=mark;
                }
            }
            Ok((rows,candidates,edits))
        }).await.map_err(offline)?;
    if rows.is_empty() {
        return Err(invalid("请选择有作品名称的剧集"));
    }
    let mut entries = Vec::with_capacity(rows.len());
    let mut indices = BTreeMap::new();
    for row in rows {
        let mut v = row.data;
        if v["detected"].is_null() {
            v["detected"] = json!({});
        }
        if !v["status"].is_null() {
            v["analysis"] = json!({"status":v["status"],"peer":v["peer"],"candidates":[]});
        }
        let entry: Entry = serde_json::from_value(v).map_err(offline)?;
        indices.insert(entry.id.clone(), entries.len());
        entries.push(entry);
    }
    for row in candidates {
        let mut v = row.data;
        let fields = v.as_object_mut().unwrap();
        let id = fields.remove("item_id").unwrap();
        let entry = &mut entries[indices[id.as_str().unwrap()]];
        if let Some(analysis) = &mut entry.analysis {
            fields.retain(|_, v| !v.is_null());
            analysis["candidates"].as_array_mut().unwrap().push(v);
        }
    }
    for row in edits {
        let v = row.data;
        let entry = &mut entries[indices[v["item_id"].as_str().unwrap()]];
        let key = v["kind"].as_str().unwrap().to_owned();
        let mark = if v["suppressed"] == true {
            None
        } else {
            Some(serde_json::from_value(v).map_err(offline)?)
        };
        entry.edits.insert(key, mark);
    }
    Ok(entries)
}
pub(crate) async fn read(mut c: db::PooledConn, id: &str) -> Result<Value> {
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
        sql_query(
            "UPDATE mymedia.settings SET opening=$1, ending=$2 WHERE singleton
            RETURNING opening, ending",
        )
        .bind::<Text, _>(policy.opening)
        .bind::<Text, _>(policy.ending)
        .get_result::<ValueRow>(c)
        .await
    } else {
        sql_query("SELECT opening, ending FROM mymedia.settings WHERE singleton")
            .get_result::<ValueRow>(c)
            .await
    }
    .map_err(offline)?;
    serde_json::from_value(row.data).map_err(offline)
}
