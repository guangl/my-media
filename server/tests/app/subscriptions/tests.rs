use super::{
    BATCH, Delivery, apply, bounded, delivery, latest, read_permit,
    readiness::{Evidence, Verify},
};
use crate::media;
use serde_json::{Value, json};
use std::{fs, time::Duration};
use tempfile::tempdir;
use tokio::sync::{Semaphore, mpsc};

#[tokio::test]
async fn concurrent_polls_wait_for_one_read_slot() {
    let reads = Semaphore::new(1);
    let first = reads.acquire().await.unwrap();
    let (next, ()) = tokio::join!(
        biased;
        read_permit(&reads),
        async { drop(first) },
    );
    let next = next.expect("a concurrent poll should acquire the released slot");
    assert!(reads.try_acquire().is_err());
    drop(next);
    assert_eq!(reads.available_permits(), 1);
}

#[tokio::test]
async fn stalled_poll_does_not_queue_followers_indefinitely() {
    let reads = Semaphore::new(1);
    let first = reads.acquire().await.unwrap();
    assert!(read_permit(&reads).await.is_none());
    drop(first);
    assert!(read_permit(&reads).await.is_some());
}

fn snapshot() -> Value {
    json!({"jobs":{
        "film":{"key":"one","tag":"film","state":"完成","kind":"movie"},
        "tv":{"key":"two","tag":"tv","state":"完成","n":3},
        "private":{"key":"three","tag":"private","state":"完成"}
    },"shows":{
        "one":{"kind":"movie"},
        "two":{"kind":"series","season":2},
        "three":{"kind":"av"}
    }})
}

fn receipt() -> Value {
    json!([948, 1025, 240, 1_760_000_000_000_654_321_i64])
}

#[test]
fn bounds_large_history_queries_to_the_most_recent_completed_transfers() {
    let mut state = snapshot();
    let mut proofs = json!({});
    for i in 1..=BATCH + 17 {
        let tag = format!("tag-{i}");
        state["jobs"][&tag] = json!({"key":"one","tag":tag,"state":"完成","at":i});
        proofs[&tag] = json!([17, i, 29, 31]);
    }
    let jobs = latest(&state, &proofs);
    assert_eq!(jobs.len(), BATCH);
    assert!(
        jobs.iter()
            .all(|job| state["jobs"][&job.tag]["at"].as_u64().unwrap() > 17)
    );
    assert!(latest(&state, &Value::Null).is_empty());
}

fn facts() -> Value {
    json!({
        "path":"/private/path","fingerprint":"1:2:3:4:5:6:7:0",
        "index":0,"kind":"series","season":"02","episode":"3","available":true,
        "organizing":false,"video":true,"audio":true,"scrape":"done",
        "language":"en-GB","labels":{"title":"Coast","summary":"A voyage"},"target":true,
        "subtitles":"done","translating":false
    })
}

#[test]
fn stale_catalogue_file_notifies_the_monitor_without_leaking_paths() {
    let dir = tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("private.mkv");
    fs::write(&path, b"release").unwrap();
    let (changes, mut events) = mpsc::channel(1);
    let job = delivery(&snapshot(), "tv", &receipt()).unwrap();
    let mut values = facts();
    values["path"] = json!(path);
    values["fingerprint"] = json!(format!("{}:0", media::version(&path.metadata().unwrap())));
    let mut row = evidence(values.clone());
    row.verify_file(Some(&changes));
    assert_eq!(row.check(&job)["ready"], true);
    assert!(events.try_recv().is_err());

    // Device, inode, length and modification time still match the receipt.
    let mut stale = values["fingerprint"]
        .as_str()
        .unwrap()
        .split(':')
        .collect::<Vec<_>>();
    stale[5] = "-1";
    values["fingerprint"] = json!(stale.join(":"));
    let mut row = evidence(values.clone());
    row.verify_file(Some(&changes));
    let status = row.check(&job);
    assert_eq!(status["stage"], "media");
    assert!(!status.to_string().contains("private.mkv"));
    // The same check must fail closed with a full queue or no active watcher.
    for queue in [Some(&changes), None] {
        let mut row = evidence(values.clone());
        row.verify_file(queue);
        assert_eq!(row.check(&job)["ready"], false);
    }
    assert_eq!(events.try_recv().unwrap(), path);
    assert!(events.try_recv().is_err());
}

fn evidence(facts: Value) -> Evidence {
    let mut row: Evidence = serde_json::from_value(facts).unwrap();
    row.verify_text();
    row
}

#[test]
fn distinguishes_untranslated_prose_from_original_names_codes_and_acronyms() {
    let job = delivery(&snapshot(), "tv", &receipt()).unwrap();
    let mut record = facts();
    record["language"] = json!("zh-CN");
    record["labels"] = json!({"title":"2001: A Space Odyssey","summary":"宇航员开始新的旅程。",
        "episodeTitle":"BBC","country":"US","language":"en","genres":"科幻"});
    assert_eq!(evidence(record.clone()).check(&job)["ready"], true);
    for (key, text) in [
        ("summary", "A voyage across the ocean."),
        ("episodeSummary", "船が港を出る。"),
        ("genres", "Drama"),
        ("status", "Ended"),
        ("title", "その日の記憶"),
    ] {
        let mut foreign = record.clone();
        foreign["labels"][key] = json!(text);
        let result = evidence(foreign).check(&job);
        assert_eq!(result["stage"], "translation");
        assert!(!result.to_string().contains(text));
    }
    record["language"] = json!("en-GB");
    assert_eq!(evidence(record).check(&job)["stage"], "translation");
}

#[test]
fn checks_long_summaries_against_the_current_locale_even_for_shared_scripts() {
    let job = delivery(&snapshot(), "tv", &receipt()).unwrap();
    let mut record = facts();
    record["labels"]["summary"] = json!(
        "Une exploratrice arrive dans un village tranquille et découvre une vieille carte. Le groupe traverse un désert et trouve de l’aide dans un endroit inattendu."
    );
    assert_eq!(evidence(record.clone()).check(&job)["stage"], "translation");
    record["language"] = json!("fr-FR");
    assert_eq!(evidence(record).check(&job)["ready"], true);
}

#[test]
fn accepts_only_proven_completed_jobs_and_preserves_timestamp_precision() {
    let state = snapshot();
    let job = delivery(&state, "tv", &receipt()).unwrap();
    assert_eq!(job.prefix, "948:1025:240:1760000000:654321:");
    assert_eq!(job.episode, Some((2, 3)));
    assert_eq!(delivery(&state, "film", &receipt()).unwrap().kind, "movie");
    assert_eq!(delivery(&state, "private", &receipt()).unwrap().kind, "av");
    for proof in [
        json!([1025, 240, 111]),
        json!([-1, 1025, 240, 111]),
        json!([948, 0, 240, 111]),
        json!([948, 1025, 0, 111]),
        json!([948, 1025, 240, "111"]),
        json!([948, 1025, 240, 1.1]),
        json!([948, 1025, 240, 111, "path"]),
    ] {
        assert!(delivery(&state, "tv", &proof).is_none());
    }
    for (field, value) in [
        ("state", json!("下载中")),
        ("tag", json!("film")),
        ("n", json!(0)),
        ("key", json!("unknown")),
        ("kind", json!("av")),
    ] {
        let mut invalid = state.clone();
        invalid["jobs"]["tv"][field] = value;
        assert!(delivery(&invalid, "tv", &receipt()).is_none());
    }
    for change in [
        json!({"kind":"anime"}),
        json!({"kind":"series","season":0}),
        json!({"kind":"series","season":1000}),
    ] {
        let mut invalid = state.clone();
        invalid["shows"]["two"] = change;
        assert!(delivery(&invalid, "tv", &receipt()).is_none());
    }
}

#[test]
fn requires_playable_tracks_matching_episodes_and_a_finished_library_language_job() {
    let job = delivery(&snapshot(), "tv", &receipt()).unwrap();
    assert_eq!(evidence(facts()).check(&job)["ready"], true);
    for (field, value, stage) in [
        ("kind", json!("movie"), "awaiting_catalog"),
        ("available", json!(false), "media"),
        ("organizing", json!(true), "organizing"),
        ("season", json!("1"), "metadata"),
        ("episode", json!("4"), "metadata"),
        ("video", json!(false), "media"),
        ("audio", json!(false), "media"),
        ("language", json!("und"), "subtitles"),
        ("target", json!(false), "subtitles"),
        ("scrape", json!("translation"), "translation"),
    ] {
        let mut record = facts();
        record[field] = value;
        let result = evidence(record).check(&job);
        assert_eq!(result["stage"], stage, "{field}");
        assert_eq!(result["ready"], false);
    }
    for (field, values) in [
        (
            "scrape",
            &[
                "paused",
                "cancelled",
                "failed",
                "queued",
                "running",
                "episode",
                "missing",
                "unconfirmed",
                "/private/path",
            ][..],
        ),
        (
            "subtitles",
            &[
                "paused",
                "cancelled",
                "failed",
                "running",
                "queued",
                "retrying",
                "/private/path",
            ][..],
        ),
    ] {
        for &value in values {
            let mut record = facts();
            record[field] = json!(value);
            let result = evidence(record).check(&job);
            assert_eq!(result["ready"], false);
            assert!(!result.to_string().contains("/private/path"));
            assert!(!result["reason"].as_str().unwrap().is_empty());
        }
    }
    let mut record = facts();
    record["subtitles"] = json!("retrying");
    assert_eq!(
        evidence(record.clone()).check(&job)["reason"],
        "字幕尚未通过验收，等待自动重试"
    );
    record["translating"] = json!(true);
    assert_eq!(evidence(record.clone()).check(&job)["stage"], "translation");
    record["subtitles"] = Value::Null;
    assert_eq!(evidence(record.clone()).check(&job)["ready"], true);
    record["subtitles"] = json!("running");
    record["translating"] = json!(true);
    assert_eq!(evidence(record).check(&job)["stage"], "translation");
}

#[test]
fn missing_and_ambiguous_matches_never_adopt_another_file_or_overwrite_delivery() {
    let mut state = snapshot();
    let jobs: Vec<Delivery> = ["tv", "film", "private"]
        .iter()
        .map(|tag| delivery(&state, tag, &receipt()).unwrap())
        .collect();
    let matches = [
        vec![evidence(facts())],
        vec![],
        vec![evidence(facts()), evidence(facts())],
    ];
    apply(&mut state, &jobs, Some(&matches));
    assert_eq!(state["jobs"]["tv"]["readiness"]["ready"], true);
    for tag in ["film", "private"] {
        assert_eq!(state["jobs"][tag]["readiness"]["ready"], false);
    }
    assert_ne!(
        state["jobs"]["film"]["readiness"]["reason"],
        state["jobs"]["private"]["readiness"]["reason"]
    );
    apply(&mut state, &jobs, None);
    for tag in ["tv", "film", "private"] {
        assert_eq!(state["jobs"][tag]["state"], "完成");
        assert_eq!(state["jobs"][tag]["readiness"]["stage"], "unavailable");
    }
}

#[test]
fn uses_local_movie_artwork_only_for_a_unique_matching_delivery() {
    let mut state = snapshot();
    state["items"] = json!([{"id":"three","image":""},{"id":"one","image":"original"}]);
    let jobs = [delivery(&state, "private", &receipt()).unwrap()];
    let mut row = facts();
    row["kind"] = json!("av");
    row["poster"] = json!("https://example.invalid/art");
    apply(&mut state, &jobs, Some(&[vec![evidence(row.clone())]]));
    assert_eq!(state["items"][0]["image"], "");
    row["poster"] = json!(format!(
        "/images/posters/{}-1440-q90-v1.webp",
        "a".repeat(64)
    ));
    apply(
        &mut state,
        &jobs,
        Some(&[vec![evidence(row.clone()), evidence(row.clone())]]),
    );
    assert_eq!(state["items"][0]["image"], "");
    apply(&mut state, &jobs, Some(&[vec![evidence(row.clone())]]));
    assert_eq!(state["items"][0]["image"], row["poster"]);
    assert_eq!(state["items"][1]["image"], "original");
}

#[test]
fn local_movies_require_private_evidence_and_keep_artwork_off_the_dashboard() {
    let mut state = snapshot();
    state["shows"]["one"]["ref"] = json!("local:one");
    state["items"] = json!([{"id":"one","image":""}]);
    let jobs = latest(&state, &json!({"film":receipt()}));
    assert_eq!(jobs[0].kind, "av");
    let mut row = facts();
    row["kind"] = json!("movie");
    apply(&mut state, &jobs, Some(&[vec![evidence(row.clone())]]));
    assert_eq!(
        state["jobs"]["film"]["readiness"]["stage"],
        "awaiting_catalog"
    );
    row["kind"] = json!("av");
    row["poster"] = json!(format!(
        "/images/posters/{}-1440-q90-v1.webp",
        "b".repeat(64)
    ));
    apply(&mut state, &jobs, Some(&[vec![evidence(row)]]));
    assert_eq!(state["jobs"]["film"]["readiness"]["ready"], true);
    assert_eq!(state["items"][0]["image"], "");
    state["shows"]["one"]["ref"] = json!("local:other");
    assert_eq!(latest(&state, &json!({"film":receipt()}))[0].kind, "movie");
}

#[tokio::test(flavor = "current_thread")]
async fn a_timed_out_worker_keeps_its_slot_without_blocking_snapshot_reads() {
    static SLOW: Semaphore = Semaphore::const_new(1);
    static READ: Semaphore = Semaphore::const_new(1);
    let (resume, wait) = std::sync::mpsc::channel();
    let timeout = bounded(&SLOW, Duration::from_millis(20), move || {
        wait.recv_timeout(Duration::from_secs(3))
            .map_err(|_| "worker stalled")
    })
    .await
    .unwrap_err();
    assert_eq!(timeout.0, 504);
    assert_eq!(SLOW.available_permits(), 0);
    assert_eq!(
        bounded(&READ, Duration::from_secs(1), || Ok(42))
            .await
            .unwrap(),
        42
    );
    assert_eq!(
        bounded(&SLOW, Duration::from_secs(1), || Ok(()))
            .await
            .unwrap_err()
            .0,
        503
    );
    resume.send(()).unwrap();
    let _permit = tokio::time::timeout(Duration::from_secs(1), SLOW.acquire())
        .await
        .unwrap()
        .unwrap();
}
