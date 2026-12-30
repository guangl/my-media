use crate::media::segments::fingerprint;
use crate::{
    infrastructure::db::ValueRow,
    infrastructure::db::{self, Result, offline},
    infrastructure::resources,
    library, media,
};
use diesel::{sql_query, sql_types::Bool};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{path::Path, time::Duration};
use tokio::time::{Instant, sleep, timeout, timeout_at};

#[cfg(test)]
#[path = "../../../../tests/app/tasks/background/analysis/tests.rs"]
mod tests;

#[derive(Deserialize)]
struct Task {
    lease: String,
    files: Option<Vec<File>>,
    previous: Option<File>,
}

#[derive(Deserialize)]
struct File {
    id: String,
    root: String,
    path: String,
    version: String,
    duration: f64,
    number: String,
}
impl File {
    fn valid(&self) -> bool {
        self.duration.is_finite()
            && self.duration > 0.
            && library::check_root(&self.root)
                .is_some_and(|root| Path::new(&self.path).starts_with(root))
            && media::same(&self.path, &self.version)
    }
}

async fn compare(files: [&File; 2], completed: Option<&AtomicU64>) -> Option<Vec<Value>> {
    let [a, b] = files;
    if !files.iter().all(|f| f.valid()) {
        return None;
    }
    let mut candidates = Vec::new();
    for kind in ["op", "ed"] {
        let windows = files
            .iter()
            .map(|f| {
                let length = (f.duration / 2.).min(240.);
                let start = if kind == "op" {
                    0.
                } else {
                    f.duration - length
                };
                (start, length)
            })
            .collect::<Vec<_>>();
        let mut extracted = false;
        for visual in [false, true] {
            let mut samples = Vec::new();
            for (file, &(start, length)) in files.iter().zip(&windows) {
                let Some(sample) = fingerprint::samples(&file.path, start, length, visual).await
                else {
                    break;
                };
                samples.push(sample);
            }
            if samples.len() != 2 {
                continue;
            }
            extracted = true;
            if let Some((start, end, interrupted, theme)) = tokio::task::spawn_blocking(move || {
                if let Some((start, end)) =
                    media_fingerprint_core::theme(&samples[0].1, &samples[1].1)
                {
                    Some((start, end, false, true))
                } else {
                    media_fingerprint_core::align(&samples[0].0, &samples[1].0, visual)
                        .map(|(start, end, manual)| (start, end, manual, false))
                }
            })
            .await
            .ok()?
                && end + windows[0].0 <= a.duration
                && end - start <= b.duration
            {
                let mut candidate =
                    json!({"kind":kind,"start":start+windows[0].0,"end":end+windows[0].0});
                if theme {
                    candidate["theme"] = json!(true);
                    candidate["bounded"] = json!(true);
                }
                if interrupted {
                    candidate["manualOnly"] = json!(true);
                }
                candidates.push(candidate);
                break;
            }
        }
        if !extracted {
            return None;
        }
        if let Some(counter) = completed {
            counter.fetch_add(2, Relaxed);
        }
    }
    files.iter().all(|f| f.valid()).then_some(candidates)
}

// Keep a single peer per result so a replaced file invalidates all its candidates.
// At a mid-season theme change the preceding episode may match better.
async fn analyze<'a>(task: &'a Task, completed: &AtomicU64) -> Option<(&'a File, Vec<Value>)> {
    let [current, next] = task.files.as_deref()? else {
        return None;
    };
    let primary = compare([current, next], Some(completed)).await?;
    let mut best = (next, primary);
    if best.1.len() < 2
        && let Some(previous) = &task.previous
        && let Some(other) = compare([current, previous], None).await
        && other.len() > best.1.len()
    {
        best = (previous, other);
    }
    // Compare the edges to the story of the chronological neighbour, never
    // to another opening or ending. A theme change may have selected a different peer.
    if current.duration >= 300. {
        // Never let optional recaps or preview scans discard the main result.
        // A full single-thread HEVC decode can exceed the job lease by itself.
        let _ = timeout(Duration::from_secs(40), async {
            for reference in [Some(next), task.previous.as_ref()].into_iter().flatten() {
                let (Ok(a), Ok(b)) = (
                    current.number.parse::<i64>(),
                    reference.number.parse::<i64>(),
                ) else {
                    continue;
                };
                if (a - b).abs() != 1 || reference.duration < 300. || !reference.valid() {
                    continue;
                }
                if let Some(mark) = story_match(current, reference, a > b, &best.1).await
                    && reference.valid()
                {
                    best.1.push(mark);
                }
            }
        })
        .await;
        if let Some(ed) = best
            .1
            .iter_mut()
            .find(|v| v["kind"] == "ed" && v["theme"] == true)
            && timeout(Duration::from_secs(45), protect_tail(current, best.0, ed))
                .await
                .is_err()
        {
            ed["manualOnly"] = json!(true);
        }
    }
    (current.valid() && best.0.valid()).then_some(best)
}

async fn story_match(current: &File, peer: &File, recap: bool, marks: &[Value]) -> Option<Value> {
    let boundary = marks
        .iter()
        .find(|m| m["kind"] == if recap { "op" } else { "ed" });
    let length = if recap {
        boundary
            .and_then(|v| v["start"].as_f64())
            .unwrap_or(90.)
            .min(90.)
    } else {
        (current.duration - boundary.and_then(|v| v["end"].as_f64()).unwrap_or(0.)).min(60.)
    };
    if length < 4. {
        return None;
    }
    let offset = if recap { 0. } else { current.duration - length };
    let edge = fingerprint::extract(&current.path, offset, length, true).await?;
    let margin = (peer.duration / 5.).min(150.);
    let body = (peer.duration - 2. * margin).min(3600.);
    let from = if recap {
        peer.duration - margin - body
    } else {
        margin
    };
    let story = fingerprint::extract(&peer.path, from, body, true).await?;
    let (start, end) =
        tokio::task::spawn_blocking(move || media_fingerprint_core::montage(&edge, &story, recap))
            .await
            .ok()??;
    Some(
        json!({"kind":if recap{"recap"}else{"preview"},"start":offset+start,"end":offset+end,
        "manualOnly":true,"reference":peer.id,"referenceVersion":peer.version,"referenceEpisode":peer.number}),
    )
}

// Music may continue over a unique epilogue. Require a matching visual ending
// before trusting a theme that would skip all the way to EOF.
async fn protect_tail(current: &File, peer: &File, ed: &mut Value) {
    let Some(end) = ed["end"].as_f64() else {
        return;
    };
    let start = ed["start"].as_f64().unwrap_or(0.);
    let length = end - start;
    if length < 70. {
        return;
    }
    let window = (peer.duration / 2.).min(240.);
    let mut confirmed = false;
    if let Some(a) = fingerprint::extract(&current.path, start, length, true).await
        && let Some(b) =
            fingerprint::extract(&peer.path, peer.duration - window, window, true).await
        && let Some((left, right, _)) = media_fingerprint_core::align(&a, &b, true)
        && left < 5.
        && right >= length * 0.6
    {
        confirmed = true;
        if right + 3. < length {
            ed["protectedFrom"] = json!(start + right);
            ed["end"] = json!(start + right);
        }
    }
    if !confirmed {
        ed["manualOnly"] = json!(true);
    }
}

// Keep independently timed subtitle cues when slow video decoding runs out
// of time. A user edit or a chapter still takes precedence in the report.
async fn analyze_with_captions<'a>(
    task: &'a Task,
    completed: &AtomicU64,
) -> Option<(&'a File, Vec<Value>)> {
    let [current, next] = task.files.as_deref()? else {
        return None;
    };
    if !current.valid() || !next.valid() {
        return None;
    }
    let deadline = Instant::now() + Duration::from_secs(295);
    let captions = timeout(
        Duration::from_secs(35),
        fingerprint::caption_themes(&current.path, current.duration),
    )
    .await
    .unwrap_or_default();
    if captions.is_empty() {
        return analyze(task, completed).await;
    }
    let Some((peer, mut marks)) = timeout_at(deadline, analyze(task, completed))
        .await
        .ok()
        .flatten()
    else {
        return (current.valid() && next.valid()).then_some((next, captions));
    };
    for caption in captions {
        let same = |mark: &Value| mark["kind"] == caption["kind"];
        if let Some(existing) = marks.iter_mut().find(|m| same(m)) {
            if existing["protectedFrom"].is_null()
                && (existing["theme"] != true || existing["manualOnly"] == true)
            {
                *existing = caption;
            }
        } else {
            marks.push(caption);
        }
    }
    Some((peer, marks))
}

// Called by the deep-check worker only when idle. Both queues share the
// advisory lock and lease gate, including across multiple server instances.
pub(super) async fn tick(pool: &db::Db) -> Result<()> {
    let rows = sql_query(include_str!("claim.sql"))
        .bind::<Bool, _>(resources::playback_active())
        .load::<ValueRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
    let Some(first) = rows.first() else {
        return Ok(());
    };
    let mut task = Task {
        lease: first.data["lease"].as_str().unwrap().to_owned(),
        files: None,
        previous: None,
    };
    for row in rows {
        if row.data["id"].is_null() {
            continue;
        }
        let previous = row.data["previous"] == true;
        let file = serde_json::from_value(row.data).map_err(offline)?;
        if previous {
            task.previous = Some(file);
        } else {
            task.files.get_or_insert_default().push(file);
        }
    }
    let completed = AtomicU64::new(0);
    let work = timeout(
        Duration::from_secs(300),
        analyze_with_captions(&task, &completed),
    );
    tokio::pin!(work);
    let (status, peer, candidates) = loop {
        tokio::select! {
            result=&mut work => break match result {
                Ok(Some((peer,candidates)))=>("done",Some(peer),candidates),
                _=>("failed",None,Vec::new()),
            },
            _=sleep(Duration::from_secs(2))=>{
                match crate::infrastructure::leases::heartbeat(pool,"segment",&task.lease,AtomicU64::load(&completed,Relaxed) as f64).await? {
                    None=>return Ok(()),
                    Some(false)=>break ("queued",None,Vec::new()),
                    Some(true)=>{}
                }
            }
        }
    };
    let rows = candidates
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!([
                i + 1,
                v["kind"],
                v["start"],
                v["end"],
                v["theme"],
                v["bounded"],
                v["manualOnly"],
                v["protectedFrom"],
                v["reference"],
                v["referenceVersion"],
                v["referenceEpisode"]
            ])
        })
        .collect::<Vec<_>>();
    let args = [
        json!(task.lease),
        json!(status),
        json!(peer.map(|p| &p.id)),
        json!(peer.map(|p| &p.version)),
    ];
    db::batch("WITH saved AS (UPDATE mymedia.segment_analysis SET status=$2,updated=now(),lease=NULL,
        peer_id=coalesce($3::uuid,peer_id),peer_version=coalesce($4,peer_version) WHERE lease=$1::uuid RETURNING item_id)
        INSERT INTO mymedia.segment_candidate SELECT item_id,r.* FROM saved CROSS JOIN
        (VALUES ($5::integer, $6::text, $7::float8, $8::float8, $9::boolean, $10::boolean, $11::boolean, $12::float8, $13::uuid, $14::text, $15::text)) r",
        &args,&["integer","text","float8","float8","boolean","boolean","boolean","float8","uuid","text","text"],&rows)
        .map_err(offline)?.execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}
