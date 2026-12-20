use crate::{
    db::{self, Result, invalid, offline},
    shelf::uuid,
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Text},
};
use diesel_async::RunQueryDsl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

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
                if candidate["theme"] != true
                    || candidate["manualOnly"] == true
                    || self.edits.contains_key(kind)
                    || !(70.0..=151.0).contains(&(end - start))
                    || !valid_range(start, end, self.duration)
                {
                    continue;
                }
                marks.entry(kind.into()).or_insert(Mark {
                    // Leave a margin at story boundaries for imprecise matches.
                    start: if kind == "ed" { start + 2. } else { start },
                    end: if kind == "op" || self.duration - end > 1. {
                        end - 2.
                    } else {
                        end
                    },
                    source: "fingerprint".into(),
                    locked: false,
                    manual_only: false,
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
        .load::<Data>(c)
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
pub(crate) struct Request {
    generation: i64,
    revision: i64,
    #[serde(default)]
    season: bool,
    #[serde(flatten)]
    change: Change,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct External {
    episode: u32,
    kind: String,
    start: f64,
    end: f64,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
enum Change {
    Policy {
        opening: String,
        ending: String,
    },
    Set {
        kind: String,
        start: f64,
        end: f64,
        locked: bool,
        #[serde(default, rename = "manualOnly")]
        manual_only: bool,
    },
    Import {
        kind: String,
        start: f64,
        end: f64,
    },
    Analyze,
    ImportSeason {
        records: Vec<External>,
    },
    Lock {
        kind: String,
    },
    Reset {
        kind: String,
    },
    Disable {
        kind: String,
    },
    Unlock {
        kind: String,
    },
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
            .get_result::<Data>(c).await
    } else {
        sql_query("SELECT json_build_object('opening',opening,'ending',ending)::text data FROM mymedia.settings WHERE singleton")
            .get_result::<Data>(c).await
    }.map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}

fn mode(s: &str) -> bool {
    matches!(s, "off" | "manual" | "auto" | "first")
}
fn apply(e: &mut Entry, change: &Change, season: bool) -> Result<bool> {
    let kind = match change {
        Change::Policy { opening, ending } => {
            if season || !mode(opening) || !mode(ending) {
                return Err(invalid("跳过模式无效"));
            }
            e.opening.clone_from(opening);
            e.ending.clone_from(ending);
            return Ok(true);
        }
        Change::ImportSeason { .. } | Change::Analyze => unreachable!(),
        Change::Lock { kind }
        | Change::Set { kind, .. }
        | Change::Import { kind, .. }
        | Change::Reset { kind }
        | Change::Disable { kind }
        | Change::Unlock { kind } => kind,
    };
    if !matches!(kind.as_str(), "op" | "ed" | "recap" | "preview") {
        return Err(invalid("标记类别无效"));
    }
    if matches!(change, Change::Lock { .. }) {
        if season {
            return Err(invalid("请逐集锁定"));
        }
        let mut mark = e
            .effective()
            .remove(kind)
            .ok_or_else(|| invalid("没有可锁定的标记"))?;
        mark.locked = true;
        e.edits.insert(kind.clone(), Some(mark));
        return Ok(true);
    }
    if matches!(change, Change::Unlock { .. }) {
        if season {
            return Err(invalid("请逐集解锁"));
        }
        let Some(Some(m)) = e.edits.get_mut(kind) else {
            return Err(invalid("没有锁定的标记"));
        };
        m.locked = false;
        return Ok(true);
    }
    if e.edits
        .get(kind)
        .is_some_and(|v| v.as_ref().is_some_and(|m| m.locked))
    {
        return Ok(false);
    }
    match change {
        Change::Set { start, end, .. } | Change::Import { start, end, .. } => {
            if !valid_range(*start, *end, e.duration)
                || e.effective()
                    .iter()
                    .any(|(k, m)| k != kind && *start < m.end && *end > m.start)
            {
                return Err(invalid("时间范围越界或重叠，整批未保存"));
            }
            let external = matches!(change, Change::Import { .. });
            // Keep the restriction through confirmation, reanalysis and peer
            // replacement. Do not rely on the client forwarding the hint.
            let manual_only = matches!(
                change,
                Change::Set {
                    manual_only: true,
                    ..
                }
            ) || e
                .edits
                .get(kind)
                .and_then(Option::as_ref)
                .is_some_and(|m| m.manual_only && m.start < *end && m.end > *start)
                || e.analysis
                    .as_ref()
                    .and_then(|a| a["candidates"].as_array())
                    .is_some_and(|candidates| {
                        candidates.iter().any(|c| {
                            c["manualOnly"] == true
                                && c["start"].as_f64().is_some_and(|s| s < *end)
                                && c["end"].as_f64().is_some_and(|t| t > *start)
                        })
                    });
            e.edits.insert(
                kind.clone(),
                Some(Mark {
                    manual_only,
                    start: *start,
                    end: *end,
                    locked: matches!(change, Change::Set { locked: true, .. }),
                    source: if external { "external" } else { "manual" }.into(),
                }),
            );
        }
        Change::Disable { .. } => {
            e.edits.insert(kind.clone(), None);
        }
        Change::Reset { .. } => {
            e.edits.remove(kind);
        }
        _ => unreachable!(),
    }
    Ok(true)
}
// Apply different offsets per episode. Validate the final set together so a
// shifted OP can occupy the previous recap range regardless of input order.
fn import_season(rows: &mut [Entry], records: &[External]) -> Result<(usize, usize)> {
    if records.is_empty() || records.len() > 4096 || rows[0].season.is_empty() {
        return Err(invalid("请选择有季号的剧集并提供 1 至 4096 条标记"));
    }
    let mut grouped = BTreeMap::new();
    let mut unmatched = HashSet::new();
    for r in records {
        if !matches!(r.kind.as_str(), "op" | "ed" | "recap" | "preview")
            || r.start < 0.
            || r.start >= r.end
        {
            return Err(invalid("外部标记类别或时间范围无效"));
        }
        unmatched.insert(r.episode);
        let episode = grouped.entry(r.episode).or_insert_with(BTreeMap::new);
        if episode.insert(r.kind.as_str(), r).is_some() {
            return Err(invalid("同一集不能重复导入同类标记"));
        }
    }
    let (mut applied, mut skipped) = (0, 0);
    for e in rows {
        let Ok(number) = e.episode.parse::<u32>() else {
            continue;
        };
        let Some(records) = grouped.get(&number) else {
            continue;
        };
        unmatched.remove(&number);
        let mut replaced = Vec::new();
        for (&kind, r) in records {
            if matches!(e.edits.get(kind), Some(Some(mark)) if mark.locked) {
                skipped += 1;
                continue;
            }
            if !valid_range(r.start, r.end, e.duration) {
                return Err(invalid("外部标记超出剧集时长，整批未保存"));
            }
            e.edits.insert(
                kind.into(),
                Some(Mark {
                    start: r.start,
                    end: r.end,
                    locked: false,
                    source: "external".into(),
                    manual_only: true,
                }),
            );
            replaced.push(kind);
            applied += 1;
        }
        let effective = e.effective();
        for kind in replaced {
            let m = &effective[kind];
            if effective
                .iter()
                .any(|(k, n)| k != kind && m.start < n.end && n.start < m.end)
            {
                return Err(invalid("导入的标记与其他片段重叠，整批未保存"));
            }
        }
    }
    if !unmatched.is_empty() {
        return Err(invalid("部分集号在本季没有可用版本，整批未保存"));
    }
    Ok((applied, skipped))
}

pub(crate) async fn write(c: &mut db::Conn, id: &str, r: Request) -> Result<Value> {
    let mut rows = load(c, id, r.season).await?;
    let stale = || invalid("剧集或设置已变化，请刷新后重试");
    if rows[0].generation != r.generation || rows[0].revision != r.revision {
        return Err(stale());
    }
    if matches!(r.change, Change::Analyze) {
        if !r.season || rows[0].season.is_empty() {
            return Err(invalid("请选择有季号的剧集并确认分析本季"));
        }
        return analysis::enqueue(c, id, r.revision).await;
    }
    let (applied, skipped) = if let Change::ImportSeason { records } = &r.change {
        if !r.season {
            return Err(invalid("请确认导入本季"));
        }
        import_season(&mut rows, records)?
    } else {
        let mut applied = 0;
        for e in &mut rows {
            if apply(e, &r.change, r.season)? {
                applied += 1;
            }
        }
        (applied, rows.len() - applied)
    };
    let changes: Vec<_> = rows
        .iter()
        .map(|e| json!({"id":e.id,"revision":e.revision,"version":e.version,"edits":e.edits}))
        .collect();
    if applied == 0 {
        return Err(invalid("已锁定，请先解锁"));
    }
    let n = sql_query(include_str!("write.sql"))
        .bind::<Text, _>(id)
        .bind::<Text, _>(json!(changes).to_string())
        .bind::<BigInt, _>(r.generation)
        .bind::<Text, _>(&rows[0].opening)
        .bind::<Text, _>(&rows[0].ending)
        .execute(c)
        .await
        .map_err(offline)?;
    if n != rows.len() {
        return Err(stale());
    }
    Ok(json!({"applied":applied,"skipped":skipped}))
}
