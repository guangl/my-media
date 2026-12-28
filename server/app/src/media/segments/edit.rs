use super::{Entry, Mark, analysis, load, valid_range};
use crate::infrastructure::db::{self, Result, invalid, offline};
use diesel::{
    sql_query,
    sql_types::{Array, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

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

pub(super) fn mode(s: &str) -> bool {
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
    if applied == 0 {
        return Err(invalid("已锁定，请先解锁"));
    }
    let mut marks = Vec::new();
    let mut changes = Vec::new();
    for e in &rows {
        changes.push(json!([e.id, e.version, e.revision]));
        for (kind, mark) in &e.edits {
            let fields = json!(mark);
            marks.push(json!([
                e.id,
                e.version,
                kind,
                mark.is_none(),
                fields["start"],
                fields["end"],
                fields["locked"],
                fields["source"],
                fields["manual_only"]
            ]));
        }
    }
    c.transaction::<_,diesel::result::Error,_>(async |c|{
        let args=[json!(id),json!(r.generation),json!(rows[0].opening),json!(rows[0].ending)];
        let n=db::batch(include_str!("write.sql"),&args,&["uuid","text","bigint"],&changes)?.execute(c).await?;
        if n!=1{return Err(diesel::result::Error::RollbackTransaction);}
        sql_query("DELETE FROM mymedia.skip_mark m USING mymedia.catalog_item c
                   WHERE m.item_id=c.id AND m.version=c.fingerprint AND c.id=ANY($1::text[]::uuid[])")
            .bind::<Array<Text>,_>(rows.iter().map(|e|&e.id).collect::<Vec<_>>()).execute(c).await?;
        db::insert(c,"INSERT INTO mymedia.skip_mark(item_id,version,kind,suppressed,starts,ends,locked,source,manual_only)",
            &["uuid","text","text","boolean","float8","float8","boolean","text","boolean"], &marks).await
    }).await.map_err(|e|match e {diesel::result::Error::RollbackTransaction=>stale(),other=>offline(other)})?;
    Ok(json!({"applied":applied,"skipped":skipped}))
}
