use super::harvest::automatic::{self, Choice};
use super::{Data, Source, chinese_field, chinese_text, kind, localized_field, string};
use crate::db::{Result, offline};
use crate::mymedia::v1::Candidate;
use crate::{System, catalog, db, library, playback, scanner};
use chrono::{NaiveDate, Utc};
use connectrpc::{ConnectError, ErrorCode};
use diesel::OptionalExtension;
use diesel::sql_query;
use diesel::sql_types::{BigInt, Bool, Integer, Nullable, Text};
use diesel_async::RunQueryDsl;
use futures_util::future::join_all;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use thumbnail::frame;
use tokio::sync::{Mutex, MutexGuard, watch};

mod mapping;
mod thumbnail;

fn episode_interval(fields: &Value, custom: i32, fallback: i32) -> i32 {
    if ["episodeTitle", "episodeSummary", "still"]
        .iter()
        .any(|key| string(&fields[key]).is_empty())
    {
        fallback
    } else if custom > 0 {
        custom
    } else if fields["_episodeFallback"] == "ja" {
        fallback.min(7)
    } else {
        365
    }
}

fn refresh_days(fields: &Value, custom: i32, today: NaiveDate) -> i32 {
    if custom > 0 {
        return custom;
    }
    if string(&fields["title"]).is_empty() || string(&fields["summary"]).is_empty() {
        return 1;
    }
    let status = fields
        .get("_machineSource")
        .and_then(|v| v.get("status"))
        .unwrap_or(&fields["status"]);
    let date = match string(status).to_lowercase().as_str() {
        "ended" | "canceled" | "完结" | "已完结" | "finished" => string(&fields["ended"]),
        "released" => string(&fields["date"]),
        _ => return 1,
    };
    match NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
        Ok(d) if (today - d).num_days() >= 30 => 30,
        Ok(d) if d <= today => 7,
        _ => 1,
    }
}

fn ordinal(text: &str) -> bool {
    text.strip_prefix('第')
        .and_then(|s| s.strip_suffix(['話', '话', '集', '回']))
        .is_some_and(|n| n.trim().parse::<u32>().is_ok())
}

fn merge(old: &mut Value, new: &Value, locks: &[String], force: bool, language: &str) {
    if let Some(rows) = new["_credits"].as_array().filter(|rows| !rows.is_empty()) {
        old["_credits"] = json!(rows);
    }
    if new.get("_setId").is_some() {
        old["_setId"] = new["_setId"].clone();
        old["_setMovie"] = new["_setMovie"].clone();
    }
    for key in catalog::FIELDS {
        let v = string(&new[key]);
        if v.is_empty() || locks.iter().any(|s| s == key) {
            continue;
        }
        let previous = string(&old[key]);
        let machine = old["_machine"][key] == old[key] && !previous.is_empty();
        if machine && old["_machineTarget"][key] == language && old["_machineSource"][key] == v {
            continue;
        }
        let localized = localized_field(language, key);
        let replace_number = key == &"episodeTitle" && ordinal(&previous) && !ordinal(&v);
        if key == &"episodeTitle" && ordinal(&v) && !previous.is_empty() && !ordinal(&previous) {
            continue;
        }
        if localized && !replace_number && chinese_text(&previous) && !chinese_field(new, key) {
            continue;
        }
        let official = (!localized || chinese_field(new, key)) && machine;
        if force
            || official
            || (*key == "still"
                && crate::poster::is_poster(&previous)
                && v.starts_with("https://image.tmdb.org/"))
            || replace_number
            || previous.is_empty()
            || (localized
                && key.starts_with("episode")
                && !super::japanese(&previous)
                && super::japanese(&v))
            || (localized && !chinese_text(&previous) && chinese_field(new, key))
            || matches!(
                *key,
                "rating"
                    | "votes"
                    | "tmdbScore"
                    | "tmdbVotes"
                    | "bangumiScore"
                    | "bangumiVotes"
                    | "episodeAirDate"
                    | "status"
                    | "ended"
            )
        {
            for marker in ["_machine", "_machineSource", "_machineTarget"] {
                if let Some(markers) = old.get_mut(marker).and_then(Value::as_object_mut) {
                    markers.remove(*key);
                }
            }
            old[key] = json!(v)
        }
    }
}

#[derive(serde::Deserialize)]
struct Job {
    id: String,
    claim: String,
    library_id: String,
    queued_ms: u64,
    #[serde(skip, default = "Instant::now")]
    claimed: Instant,
    revision: i64,
    path: String,
    root: String,
    fingerprint: String,
    #[serde(default)]
    needs_video_details: bool,
    identification: Option<Value>,
    kind: String,
    language: String,
    series: String,
    year: String,
    season: String,
    episode: String,
    fields: Value,
    locked: Vec<String>,
    provider: String,
    automatic: bool,
    external_id: String,
    force_refresh: bool,
    days: i32,
    thumbnail: String,
}

// Late-night anime may be indexed by broadcast day or calendar day. Only
// accept that offset for text when both premieres have the same offset.
fn shifted_episode(fields: &Value, other: &Value) -> bool {
    let delta = |key: &str| {
        let date = |v: &Value| NaiveDate::parse_from_str(&string(&v[key]), "%Y-%m-%d").ok();
        Some((date(fields)? - date(other)?).num_days())
    };
    !string(&fields["original"]).is_empty()
        && fields["original"] == other["original"]
        && matches!(delta("date"), Some(-1 | 1))
        && delta("date") == delta("episodeAirDate")
}

fn combine(
    fields: &mut Value,
    other: &Value,
    provider: &str,
    language: &str,
    allow_shift: bool,
) -> bool {
    for key in ["imdb", "date"] {
        let a = string(&fields[key]);
        let b = string(&other[key]);
        let conflict = if key == "date" {
            a.get(..4) != b.get(..4)
        } else {
            a != b
        };
        if !a.is_empty() && !b.is_empty() && conflict {
            return false;
        }
    }
    let air = string(&fields["episodeAirDate"]);
    let other_air = string(&other["episodeAirDate"]);
    let same_episode = if !air.is_empty() && !other_air.is_empty() {
        // Bangumi sometimes omits leading zeros in month and day.
        NaiveDate::parse_from_str(&air, "%Y-%m-%d")
            .is_ok_and(|date| NaiveDate::parse_from_str(&other_air, "%Y-%m-%d") == Ok(date))
    } else {
        let title = string(&fields["episodeTitle"]);
        !title.is_empty() && title == string(&other["episodeTitle"])
    };
    let shifted = !same_episode && allow_shift && shifted_episode(fields, other);
    for &key in catalog::FIELDS {
        let candidate = string(&other[key]);
        let promote = localized_field(language, key)
            && chinese_field(other, key)
            && !chinese_field(fields, key);
        if !same_episode
            && !(shifted && promote)
            && matches!(
                key,
                "episodeTitle" | "episodeAirDate" | "episodeSummary" | "still"
            )
        {
            continue;
        }
        let preferred = match provider {
            "bangumi" => matches!(
                key,
                "voices" | "characters" | "tags" | "bangumiScore" | "bangumiVotes"
            ),
            "tvmaze" => key == "episodeAirDate",
            "tmdb" => matches!(
                key,
                "poster" | "backdrop" | "logo" | "still" | "gallery" | "tmdbScore" | "tmdbVotes"
            ),
            _ => false,
        };
        if !candidate.is_empty() && (preferred || promote || string(&fields[key]).is_empty()) {
            fields[key] = other[key].clone();
            if other["_zh"][key] == true {
                fields["_zh"][key] = json!(true);
            }
        }
    }
    true
}

pub(crate) fn tmdb_hint<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[tmdbid=([0-9]+)\]").unwrap());
    let relative = Path::new(path).strip_prefix(root).ok()?.to_str()?;
    let mut ids = TAG
        .captures_iter(relative)
        .map(|m| m.get(1).unwrap().as_str());
    let first = ids.next()?;
    (super::valid_id("tmdb", first) && ids.all(|id| id == first)).then_some(first)
}

impl Job {
    fn tmdb_hint(&self) -> Option<&str> {
        tmdb_hint(&self.path, &self.root).or_else(|| {
            if self.provider == "tmdb" && !self.external_id.is_empty() {
                return Some(&self.external_id);
            }
            self.fields["_tmdbHint"]
                .as_str()
                .filter(|id| super::valid_id("tmdb", id))
        })
    }
}

fn enabled(var: &str, library: &str) -> bool {
    match std::env::var(var) {
        Ok(value) => library_enabled(&value, library),
        Err(std::env::VarError::NotPresent) => true,
        Err(std::env::VarError::NotUnicode(_)) => false,
    }
}

fn library_enabled(value: &str, library: &str) -> bool {
    value
        .split(',')
        .map(str::trim)
        .any(|id| id == "*" || id == library)
}

fn translation_inputs(
    fields: &Value,
    source: &Value,
    locks: &[String],
    language: &str,
) -> BTreeMap<String, String> {
    // Original titles, technical identifiers, ratings and dates are evidence, not prose.
    [
        "title",
        "aliases",
        "summary",
        "country",
        "language",
        "genres",
        "tags",
        "companies",
        "movieSeries",
        "distributors",
        "actors",
        "directors",
        "voices",
        "characters",
        "seasonTitle",
        "episodeTitle",
        "episodeSummary",
        "status",
    ]
    .into_iter()
    .filter_map(|key| {
        let text = string(&fields[key]);
        let machine = fields["_machine"][key] == text;
        let chinese = matches!(language, "zh" | "zh-CN" | "zh-Hans");
        (!locks.iter().any(|k| k == key)
            && !text.is_empty()
            && !(machine && fields["_machineTarget"][key] == language)
            && (machine || text == string(&source[key]))
            && !(chinese
                && (ordinal(&text)
                    || chinese_field(fields, key)
                    || (source["_zh"][key] == true && !super::foreign_script(&text))))
            && !(key == "language"
                && text.len() <= 3
                && text.bytes().all(|c| c.is_ascii_alphabetic()))
            && text.chars().any(char::is_alphabetic))
        .then(|| (key.to_owned(), text))
    })
    .collect()
}

fn plausible_translation(language: &str, text: &str) -> bool {
    let latin = text.chars().any(|c| c.is_ascii_alphabetic());
    match language.split('-').next() {
        Some("zh") => chinese_text(text),
        Some("en") => {
            latin
                && !text
                    .chars()
                    .any(|c| matches!(c,'㐀'..='鿿'|'ぁ'..='ヿ'|'가'..='힣'))
        }
        _ => !text.trim().is_empty(),
    }
}

fn missing_fields(fields: &Value, locks: &[String], episode: bool) -> Vec<&'static str> {
    [
        "title",
        "summary",
        "genres",
        "tags",
        "episodeTitle",
        "episodeSummary",
    ]
    .into_iter()
    .filter(|key| {
        (episode || !key.starts_with("episode"))
            && !locks.iter().any(|k| k == key)
            && string(&fields[key]).is_empty()
    })
    .collect()
}

async fn complete(pool: &db::Db, job: &mut Job, source: &Value) {
    if !enabled("MYMEDIA_AUTO_AI_LIBRARIES", &job.library_id) {
        return;
    }
    let missing = missing_fields(&job.fields, &job.locked, !job.episode.is_empty());
    if missing.is_empty() {
        return;
    }
    let mut evidence = json!({});
    for key in [
        "title",
        "original",
        "summary",
        "genres",
        "tags",
        "episodeTitle",
        "episodeSummary",
        "seasonTitle",
        "date",
        "country",
        "language",
    ] {
        let text = string(&source[key]);
        if !text.is_empty() && !job.locked.iter().any(|k| k == key) {
            evidence[key] = json!(text.chars().take(2400).collect::<String>());
        }
    }
    // Series-level tags and genres must not vary with the episode being scanned.
    if !missing.iter().any(|key| key.starts_with("episode"))
        && let Some(map) = evidence.as_object_mut()
    {
        map.remove("episodeTitle");
        map.remove("episodeSummary");
        map.remove("seasonTitle");
    }
    if evidence == json!({}) {
        return;
    }
    if let Some(reply) =
        automatic::complete_fields(pool, &job.library_id, evidence, &missing, &job.language).await
    {
        for key in missing {
            let Some(text) = reply[key].as_str().map(str::trim) else {
                continue;
            };
            let limit = if key.ends_with("Summary") || key == "summary" {
                2400
            } else {
                160
            };
            if !plausible_translation(&job.language, text)
                || text.chars().count() > limit
                || text.contains("://")
                || text.contains(['<', '>', '\0'])
                || ordinal(text)
            {
                continue;
            }
            job.fields[key] = json!(text);
            job.fields["_machine"][key] = json!(text);
            job.fields["_machineTarget"][key] = json!(job.language);
        }
    }
}

// Keep the first translator's permit until its catalogue write commits. A sibling
// then reads the accepted translations, without holding a DB connection over HTTP.
static TRANSLATORS: [Mutex<()>; 256] = [const { Mutex::const_new(()) }; 256];

async fn translate(
    pool: &db::Db,
    job: &mut Job,
    id: &str,
    source: &Value,
) -> Option<MutexGuard<'static, ()>> {
    if !enabled("MYMEDIA_AUTO_TRANSLATE_LIBRARIES", &job.library_id) {
        return None;
    }
    let texts = translation_inputs(&job.fields, source, &job.locked, &job.language);
    if texts.is_empty() {
        return None;
    }
    let mut reused = BTreeMap::<String, String>::new();
    let mut permit = None;
    let shared = |key: &str| !matches!(key, "episodeTitle" | "episodeSummary" | "seasonTitle");
    if !id.is_empty() && job.provider != "av" && texts.keys().any(|k| shared(k)) {
        let digest = blake3::hash(format!("{}:{}:{id}", job.library_id, job.provider).as_bytes());
        permit = Some(TRANSLATORS[digest.as_bytes()[0] as usize].lock().await);
        if let Ok(mut conn) = db::connection(pool).await
            && let Ok(row) = sql_query("SELECT coalesce(jsonb_object_agg(k,v),'{}')::text AS data FROM (
                SELECT DISTINCT ON (t.key) t.key AS k,c.fields->'_machine'->>t.key AS v
                FROM mymedia.catalog c CROSS JOIN jsonb_each_text($5::jsonb) t
                WHERE c.library_id=$1::uuid AND c.provider=$2 AND c.external_id=$3
                AND NOT c.removed AND (c.episode<>'')=$6 AND c.fields ? '_machineSource'
                AND c.fields->'_machineSource'->>t.key=t.value AND c.fields->'_machineTarget'->>t.key=$4
                AND c.fields->>t.key=c.fields->'_machine'->>t.key AND t.key<>ALL(c.locked)
                ORDER BY t.key,c.refreshed_at DESC NULLS LAST,c.id) translations")
                .bind::<Text,_>(&job.library_id).bind::<Text,_>(&job.provider).bind::<Text,_>(id)
                .bind::<Text,_>(&job.language).bind::<Text,_>(json!(texts).to_string()).bind::<Bool,_>(!job.episode.is_empty())
                .get_result::<Data>(&mut conn).await
        {
            reused = serde_json::from_str(&row.data).unwrap_or_default();
            reused.retain(|k,v| shared(k) && plausible_translation(&job.language,v) && !ordinal(v));
        }
    }
    let mut missing = texts.clone();
    missing.retain(|k, _| !reused.contains_key(k));
    if !missing.keys().any(|k| shared(k)) {
        permit = None;
    }
    if !missing.is_empty() {
        reused.extend(automatic::translate(&job.library_id, &job.language, &missing).await);
    }
    for (key, value) in reused {
        if plausible_translation(&job.language, &value) && value != texts[&key] && !ordinal(&value)
        {
            job.fields["_machineSource"][&key] = json!(texts[&key]);
            job.fields["_machineTarget"][&key] = json!(job.language);
            job.fields["_machine"][&key] = json!(value);
            job.fields[&key] = json!(value);
        }
    }
    permit
}

async fn collect(
    pool: &db::Db,
    job: &Job,
    covers: &mut Vec<String>,
) -> Result<Option<(String, String, Value)>> {
    let mut unresolved = Vec::new();
    let result = collect_native(pool, job, covers, &mut unresolved).await?;
    if result.is_some()
        || unresolved.is_empty()
        || !job.external_id.is_empty()
        || job.root.ends_with("/.private-video")
        || job.series.trim().is_empty()
        || job.series.contains(['/', '\\'])
        || job.tmdb_hint().is_some()
        || !string(&job.fields["groupId"]).is_empty()
        || !string(&job.fields["bangumiId"]).is_empty()
        || !enabled("MYMEDIA_AUTO_AI_LIBRARIES", &job.library_id)
    {
        return Ok(result);
    }
    let movie = kind(&job.kind, &job.season, &string(&job.fields["mediaType"])) == "movie";
    let providers: Vec<_> = unresolved.iter().map(|(name, _)| *name).collect();
    let Some(choice) =
        automatic::suggest(&job.library_id, &job.series, &job.year, movie, unresolved).await
    else {
        return Ok(None);
    };
    let (names, title, id) = match choice {
        Choice::Match(name, id) => (vec![name], job.series.clone(), id),
        Choice::Search(title) => (providers, title, String::new()),
    };
    for name in names {
        if let Some((id, mut fields)) =
            collect_one(pool, job, name, &id, &title, &mut Vec::new()).await?
        {
            if name == "bangumi" {
                fields["bangumiId"] = json!(id);
            }
            fields["_aiMatch"] = json!(true);
            return Ok(Some((name.to_owned(), id, fields)));
        }
    }
    Ok(None)
}

async fn collect_native<'a>(
    pool: &db::Db,
    job: &'a Job,
    covers: &mut Vec<String>,
    unresolved: &mut Vec<(&'a str, Vec<Candidate>)>,
) -> Result<Option<(String, String, Value)>> {
    if job.kind == "movie"
        && (job.provider == "av"
            || (job.provider == "auto" && job.root.ends_with("/.private-video")))
    {
        return super::harvest::private_movie(&job.path, &job.claim, &job.fields, &job.language)
            .await;
    }
    if let Some(link) = mapping::lookup(job)? {
        let verified = job.automatic
            && job
                .identification
                .as_ref()
                .is_some_and(|i| !i["verified"].is_null());
        return link.collect(pool, job, verified).await.map(Some);
    }
    if let Some(link) = mapping::discover(pool, job).await? {
        let (provider, id, mut fields) = link.collect(pool, job, true).await?;
        fields["_identification"] = link.identity();
        return Ok(Some((provider, id, fields)));
    }
    if job.external_id.is_empty()
        && let (Some(provider), Some(id)) = (
            job.fields["_remember"]["provider"].as_str(),
            job.fields["_remember"]["id"].as_str(),
        )
        && (job.provider == "auto" || job.provider == provider)
        && super::valid_id(provider, id)
    {
        return collect_one(pool, job, provider, id, &job.series, &mut Vec::new())
            .await
            .map(|result| result.map(|(id, fields)| (provider.to_owned(), id, fields)));
    }
    if !job.automatic {
        let mut hits = Vec::new();
        let result = collect_one(
            pool,
            job,
            &job.provider,
            &job.external_id,
            &job.series,
            &mut hits,
        )
        .await?;
        if matches!(job.provider.as_str(), "tmdb" | "bangumi" | "tvmaze") {
            unresolved.push((&job.provider, hits));
        }
        return Ok(result.map(|(id, fields)| (job.provider.clone(), id, fields)));
    }
    // A title search for a sequel often returns Bangumi's first season.
    // An explicit series tag alone is not evidence of an episode crosswalk.
    if job.kind == "anime"
        && job.provider == "auto"
        && job.fields["mediaType"] != "movie"
        && job.season.parse::<u32>().is_ok_and(|s| s > 1)
        && string(&job.fields["groupId"]).is_empty()
        && string(&job.fields["bangumiId"]).is_empty()
        && let Some(id) = job.tmdb_hint()
    {
        match collect_one(pool, job, "tmdb", id, &job.series, &mut Vec::new()).await {
            Err(e) if e.code == ErrorCode::InvalidArgument => {
                return Ok(Some(("auto".into(), String::new(), json!({}))));
            }
            result => {
                return result.map(|result| result.map(|(id, fields)| ("tmdb".into(), id, fields)));
            }
        }
    }
    let tv = kind(&job.kind, &job.season, &string(&job.fields["mediaType"])) == "tv";
    let mut result: Option<(String, String, Value)> = None;
    let mut failures = Vec::new();
    let mut providers = vec!["tmdb"];
    if job.kind == "anime" || !string(&job.fields["bangumiId"]).is_empty() {
        providers.push("bangumi");
    }
    if tv {
        providers.push("tvmaze");
    }
    let request = |name| async move {
        let mapped = string(&job.fields["bangumiId"]);
        let existing = if name == job.provider {
            &job.external_id
        } else if name == "tmdb" && string(&job.fields["groupId"]).is_empty() {
            job.tmdb_hint().unwrap_or("")
        } else if name == "bangumi" {
            &mapped
        } else {
            ""
        };
        let mut hits = Vec::new();
        let result = collect_one(pool, job, name, existing, &job.series, &mut hits).await;
        (name, result, hits)
    };
    // Resolve an established identity before asking supplementary sources.
    // join_all preserves merge order even if the fastest source changes.
    let mut responses = Vec::new();
    if job.provider != "auto" {
        providers.retain(|p| *p != job.provider);
        let (name, response, _) = request(job.provider.as_str()).await;
        let Some(primary) = response? else {
            return Ok(None);
        };
        responses.push((name, Ok(Some(primary)), Vec::new()));
    }
    responses.extend(join_all(providers.into_iter().map(request)).await);
    for (name, response, hits) in responses {
        match response {
            Ok(Some((id, mut data))) => {
                if name == "bangumi" {
                    data["bangumiId"] = json!(id);
                }
                if let Some((primary, _, fields)) = &mut result {
                    if name == "bangumi"
                        && (fields["_mappingConflict"] == true
                            || fields["_pendingBangumi"] == true
                            || (!string(&fields["bangumiId"]).is_empty()
                                && string(&fields["bangumiId"]) != id))
                    {
                        continue;
                    }
                    let previous = string(&fields["poster"]);
                    let allow_shift = job.kind == "anime"
                        && job.season == "1"
                        && string(&job.fields["groupId"]).is_empty()
                        && matches!(
                            (primary.as_str(), name),
                            ("bangumi", "tmdb") | ("tmdb", "bangumi")
                        );
                    if combine(fields, &data, name, &job.language, allow_shift) {
                        covers.extend([previous, string(&data["poster"])]);
                    }
                } else {
                    result = Some((name.to_owned(), id, data));
                }
            }
            Ok(None) => unresolved.push((name, hits)),
            Err(e)
                if e.code == ErrorCode::InvalidArgument
                    && name == "tmdb"
                    && job.provider != "tmdb" =>
            {
                if !tv && job.kind != "anime" && string(&job.fields["bangumiId"]).is_empty() {
                    return Ok(Some(("auto".into(), String::new(), json!({}))));
                }
            }
            Err(e) => failures.push(e.message.unwrap_or_default()),
        }
    }
    if result.is_none() && !failures.is_empty() {
        return Err(ConnectError::unavailable(failures.join("；")));
    }
    Ok(result)
}

fn set_batch(src: &mut Source, job: &Job) {
    if !job.season.is_empty() || job.kind == "movie" {
        if let Some((_, force)) = &mut src.cache {
            *force = job.force_refresh;
        }
        src.batch = Some((
            job.library_id.clone(),
            job.claimed
                .checked_sub(Duration::from_millis(job.queued_ms))
                .unwrap_or(job.claimed),
        ));
    }
}

async fn collect_one(
    pool: &db::Db,
    job: &Job,
    provider: &str,
    existing: &str,
    title: &str,
    hits: &mut Vec<Candidate>,
) -> Result<Option<(String, Value)>> {
    let label = match provider {
        "tmdb" => "TMDB",
        "bangumi" => "Bangumi",
        "tvmaze" => "TVmaze",
        "wikidata" => "Wikidata",
        _ => "元数据来源",
    };
    // Only provider errors constructed locally are safe for the catalog.
    let context = |stage: &str, error: ConnectError| {
        let reason = error.message.as_deref().unwrap_or("来源不可用");
        ConnectError::new(error.code, format!("{label} {stage}失败，{reason}"))
    };
    let mut src = Source::load(
        pool,
        provider,
        &job.language,
        kind(&job.kind, &job.season, &string(&job.fields["mediaType"])),
    )
    .await
    .map_err(|e| context("读取配置", e))?;
    set_batch(&mut src, job);
    let Some(id) = src
        .resolve(existing, title, &job.year, job.kind == "anime", hits)
        .await
        .map_err(|e| context("搜索", e))?
    else {
        return Ok(None);
    };
    let mut fields = src
        .detail(
            &id,
            &job.season,
            &job.episode,
            &string(&job.fields["groupId"]),
        )
        .await
        .map_err(|e| context("读取详情", e))?;
    let mapped = string(&job.fields["bangumiId"]);
    let relations =
        if !job.automatic && src.name != "bangumi" && super::valid_id("bangumi", &mapped) {
            match Source::load(pool, "bangumi", &job.language, "tv".into()).await {
                Ok(mut secondary) => {
                    set_batch(&mut secondary, job);
                    if secondary
                        .supplement(&mapped, &job.season, &job.episode, &mut fields)
                        .await
                        .is_err()
                    {
                        tracing::warn!("Bangumi 补充资料不可用或分集不唯一，保留主来源资料");
                    }
                    secondary.relations(pool, &mapped).await
                }
                Err(error) => Err(error),
            }
        } else {
            src.relations(pool, &id).await
        };
    if relations.is_err() {
        tracing::warn!("关联作品刷新失败，保留上次记录");
    }
    if src.collection(pool, &fields).await.is_err() {
        tracing::warn!("合集刷新失败，保留已有资料");
    }
    if src
        .guide(
            pool,
            &id,
            &job.season,
            &string(&job.fields["groupId"]),
            &fields,
        )
        .await
        .is_err()
    {
        tracing::warn!(provider=%src.name,"无法更新分集表，保留上次核对数据");
    }
    if job.kind == "anime"
        && job.automatic
        && provider == "tmdb"
        && string(&job.fields["groupId"]).is_empty()
        && !job.locked.iter().any(|s| s == "bangumiId")
    {
        mapping::supplement(pool, job, &id, &mut fields).await;
    }
    Ok(Some((id, fields)))
}

async fn stale(pool: &db::Db, job: &Job) -> Result<()> {
    // Losing the mount during collection does not imply a changed file.
    // Keep the original due time and retry budget until the root returns.
    if library::check_root(&job.root).is_none() {
        sql_query(
            "WITH released AS (
            UPDATE mymedia.catalog SET claim=NULL,claimed_until=NULL
            WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3
            RETURNING library_id,root
        ) UPDATE mymedia.library l SET unavailable=array_append(l.unavailable,r.root)
          FROM released r WHERE l.id=r.library_id AND NOT l.retired
          AND r.root=ANY(l.roots) AND NOT r.root=ANY(l.unavailable)",
        )
        .bind::<Text, _>(&job.id)
        .bind::<Text, _>(&job.claim)
        .bind::<BigInt, _>(job.revision)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        return Ok(());
    }
    sql_query("WITH stale AS (
        UPDATE mymedia.catalog SET claim=NULL,claimed_until=NULL,fingerprint=fingerprint||':stale',problem='等待重新检查文件',refresh_at=NULL,revision=revision+1
        WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3 RETURNING library_id
    ) UPDATE mymedia.library SET dirty_at=now() WHERE id IN (SELECT library_id FROM stale)")
        .bind::<Text,_>(&job.id).bind::<Text,_>(&job.claim).bind::<BigInt,_>(job.revision)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

async fn refresh(pool: &db::Db, gate: &Mutex<()>) -> Result<bool> {
    let guard = gate.lock().await;
    let row=sql_query("WITH gate AS MATERIALIZED (SELECT mymedia.in_window('metadata') AND mymedia.work_claim('metadata',$1) locked), due AS (
      SELECT c.id FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id,gate
      WHERE gate.locked AND NOT removed AND missing_since IS NULL AND problem='' AND NOT (root=ANY(l.unavailable))
      AND c.note<>'等待入库整理' AND refresh_at<=now() AND (claim IS NULL OR claimed_until<now())
      ORDER BY refresh_priority DESC,refresh_at,c.id LIMIT 1 FOR UPDATE OF c SKIP LOCKED)
      UPDATE mymedia.catalog c SET claim=gen_random_uuid(),claimed_until=now()+interval '2 minutes'
      FROM due,mymedia.library l WHERE c.id=due.id AND l.id=c.library_id
      RETURNING (to_jsonb(c)||jsonb_build_object(
      'needs_video_details',coalesce(NOT (c.media_info ? 'fileBytes'),true),
      'identification',(SELECT jsonb_build_object('bangumi',coalesce(e.bangumi,0),'bangumi_episode',coalesce(a.bangumi_episode,0),'targets',CASE WHEN a.bangumi_episode IS NULL THEN jsonb_build_array(a.verified_target) ELSE e.targets END,'air',a.air,'verified',a.verified_target)
        FROM mymedia.anime_identification a LEFT JOIN mymedia.anime_episode e USING(bangumi_episode)
        WHERE a.item_id=c.id AND a.fingerprint=c.fingerprint),'queued_ms',floor(greatest(0,extract(epoch from (now()-c.refresh_at))*1000))::bigint,'kind',l.kind,'automatic',l.provider='auto' AND (c.provider='auto' OR coalesce(c.fields->>'_automatic','')='true'),'language',l.language,'days',COALESCE((l.rules->>'refreshDays')::int,0)))::text AS data")
      .bind::<Bool,_>(playback::active()).get_result::<Data>(&mut db::connection(pool).await?).await.optional().map_err(offline)?;
    drop(guard);
    let Some(row) = row else { return Ok(false) };
    let mut j: Job = serde_json::from_str(&row.data).map_err(offline)?;
    let fresh =
        |j: &Job| scanner::same(&j.path, &j.fingerprint) && library::check_root(&j.root).is_some();
    if !fresh(&j) {
        stale(pool, &j).await?;
        return Ok(true);
    }
    let details = if j.needs_video_details
        && matches!(
            j.kind.as_str(),
            "movie" | "series" | "anime" | "documentary"
        ) {
        scanner::probe::missing_video_details(&j.path, &j.fingerprint).await
    } else {
        None
    };
    let private = j.root.ends_with("/.private-video");
    let thumbnail = if private || j.provider == "av" || j.locked.iter().any(|k| k == "poster") {
        j.thumbnail.clone()
    } else {
        frame(&j).await
    };
    let mut covers = Vec::new();
    let mut identification = Value::Null;
    let failure_note;
    let mut translation_permit = None;
    let mut collected = false;
    let (id, note, days) = if j.provider == "local" {
        (String::new(), "等待指定来源", 0)
    } else {
        match collect(pool, &j, &mut covers).await {
            Ok(Some((_, id, _))) if id.is_empty() => (id, "已本地识别，未配置 TMDB", 1),
            Ok(Some((provider, id, new))) => {
                if j.automatic
                    && new["_mappedEpisode"] == true
                    && (j.provider == "bangumi"
                        || j.fields["episodeAirDate"] != new["episodeAirDate"])
                {
                    mapping::clear_previous_episode(&mut j.fields, &j.locked);
                }
                identification = new["_identification"].clone();
                if new["_inferredChapter"] == true {
                    j.fields["_inferredChapter"] = json!(true);
                } else if new.get("_identification").is_some() {
                    j.fields.as_object_mut().unwrap().remove("_inferredChapter");
                }
                if new["_aiMatch"] == true {
                    j.fields["_aiMatch"] = json!({"provider":provider,"id":id});
                }
                collected = new["_mappingConflict"] != true && new["_pendingBangumi"] != true;
                j.provider = provider;
                if j.automatic {
                    j.fields["_automatic"] = json!(true);
                }
                covers.push(string(&new["poster"]));
                if private
                    && (j.language.starts_with("zh") || j.language.starts_with("ja"))
                    && !j.locked.iter().any(|key| key == "summary")
                    && string(&j.fields["summary"]).contains("JAV Database")
                {
                    j.fields["summary"] = Value::Null;
                }
                if let Some(aliases) = new["aliases"].as_str().filter(|a| !a.is_empty()) {
                    j.fields["_sourceAliases"] = json!(aliases);
                }
                merge(&mut j.fields, &new, &j.locked, j.force_refresh, &j.language);
                complete(pool, &mut j, &new).await;
                translation_permit = translate(pool, &mut j, &id, &new).await;
                if j.kind == "anime"
                    && j.language.starts_with("zh")
                    && !j.episode.is_empty()
                    && !private
                {
                    let text = ["episodeTitle", "episodeSummary"].map(|k| string(&j.fields[k]));
                    let has_ja = text.iter().any(|v| super::japanese(v));
                    let original = text
                        .iter()
                        .any(|v| super::japanese(v) && super::foreign_script(v));
                    j.fields["_episodeFallback"] = if has_ja
                        && !text
                            .iter()
                            .any(|v| v.chars().any(|c| matches!(c, '가'..='힣')))
                    {
                        json!(if original { "ja" } else { "zh" })
                    } else {
                        Value::Null
                    };
                }
                if j.provider == "av"
                    && !j.locked.iter().any(|f| f == "poster")
                    && crate::poster::is_poster(&string(&new["poster"]))
                {
                    j.fields["poster"] = new["poster"].clone();
                }
                (
                    id,
                    if new["_mappingConflict"] == true {
                        "已采集，分集资料待自动复查"
                    } else if new["_pendingBangumi"] == true {
                        "已采集，分集资料待补全"
                    } else {
                        "已采集"
                    },
                    if new["_pendingBangumi"] == true
                        || j.days == 0
                            && !j.episode.is_empty()
                            && ["episodeTitle", "episodeSummary", "still"].iter().any(|k| {
                                !j.locked.iter().any(|s| s == k)
                                    && (string(&j.fields[k]).is_empty()
                                        || (localized_field(&j.language, k)
                                            && j.fields["_episodeFallback"] != "ja"
                                            && super::foreign_script(&string(&j.fields[k]))))
                            })
                    {
                        1
                    } else {
                        let days = refresh_days(&j.fields, j.days, Utc::now().date_naive());
                        if j.days == 0
                            && (j.fields["_episodeFallback"] == "ja"
                                || ordinal(&string(&j.fields["episodeTitle"]))
                                || new["_mappingConflict"] == true)
                        {
                            days.min(7)
                        } else {
                            days
                        }
                    },
                )
            }
            Ok(None) if private => (String::new(), "未识别到番号", 0),
            Ok(None) => (String::new(), "未找到唯一匹配", 1),
            Err(_) if private => (j.external_id.clone(), "番号来源暂无有效资料", -1),
            Err(error) => {
                failure_note = error.message.unwrap_or_else(|| "元数据来源不可用".into());
                (j.external_id.clone(), failure_note.as_str(), -1)
            }
        }
    };
    // Keep private artwork local and never take a shared root's poster.
    if private
        && string(&j.fields["poster"]).is_empty()
        && !j.locked.iter().any(|key| key == "poster")
        && let Some(url) = crate::poster::import(&j.path, &j.root, &j.claim).await
    {
        j.fields["poster"] = json!(url);
    }
    let thumbnail = thumbnail::best(&j, thumbnail, covers).await;
    for key in ["backdrop", "logo", "still"] {
        if private && key == "logo" {
            continue;
        }
        let current = string(&j.fields[key]);
        if j.locked.iter().any(|field| field == key)
            || (!current.is_empty() && !crate::poster::is_poster(&current))
        {
            continue;
        }
        let image = match key {
            "backdrop" => crate::poster::backdrop(&j.path, &j.root, &j.claim).await,
            "logo" => crate::poster::logo(&j.path, &j.root, &j.claim).await,
            _ => crate::poster::still(&j.path, &j.claim).await,
        };
        if let Some(url) = image {
            j.fields[key] = json!(url);
        } else if key == "still"
            && current.is_empty()
            && days >= 0
            && (!j.episode.is_empty()
                || j.kind == "movie"
                    && j.provider != "local"
                    && string(&j.fields["gallery"]).is_empty())
            && let Some(url) = thumbnail::episode_frame(&j).await
        {
            j.fields[key] = json!(url);
        }
    }
    // Only a full local jacket can double as the private backdrop.
    if private
        && string(&j.fields["backdrop"]).is_empty()
        && !j.locked.iter().any(|field| field == "backdrop")
    {
        let poster = string(&j.fields["poster"]);
        if crate::poster::is_poster(&poster) {
            let (width, height) = crate::poster::cover_size(&poster).await;
            if width > height && height > 0 {
                j.fields["backdrop"] = json!(poster);
            }
        }
    }
    // Local frame extraction can supply the last missing field.
    let days = if collected && !j.episode.is_empty() {
        episode_interval(&j.fields, j.days, days)
    } else {
        days
    };
    if !private {
        super::artwork::persist(&j.fields).await;
    }
    let n = if fresh(&j) {
        sql_query("WITH saved AS (UPDATE mymedia.catalog SET provider=$9,external_id=$4,fields=$5::jsonb,thumbnail=$7,
        media_info=CASE WHEN $11::jsonb IS NULL OR media_info ? 'fileBytes' THEN media_info
            ELSE coalesce(media_info,'{}'::jsonb)||$11::jsonb END,
        series=CASE WHEN $9='av' AND $4<>'' AND root LIKE '%/.private-video'
            AND NOT ('series'=ANY(locked)) AND ltrim(series,'@')=$4 THEN $4 ELSE series END,
        note=CASE WHEN $8>=0 OR w.retries=0 THEN $6 WHEN refresh_failures>=w.retries THEN $6||'，次日自动重试'
                  ELSE $6||'，稍后重试' END,
        claim=NULL,claimed_until=NULL,revision=revision+1,force_refresh=force_refresh AND $8<0,
        refreshed_at=now(),refresh_failures=CASE WHEN $8<0 THEN refresh_failures+1 ELSE 0 END,
        refresh_at=CASE WHEN $8=0 OR ($8<0 AND w.retries=0) THEN NULL WHEN $8<0 AND refresh_failures>=w.retries THEN now()+interval '1 day'
         WHEN $8<0 THEN now()+make_interval(secs=>w.delay) ELSE now()+make_interval(days=>$8) END
        FROM (SELECT retries,delay FROM mymedia.work_limit WHERE kind='metadata') w
        WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3 AND claimed_until>now() AND NOT removed RETURNING id,fingerprint),
        linked AS (INSERT INTO mymedia.anime_identification AS a(item_id,fingerprint,bangumi_episode,air,verified_target)
        SELECT id,fingerprint,nullif(($10::jsonb->>'bid')::int,0),($10::jsonb->>'air')::date,$10::jsonb->'target' FROM saved WHERE $10::jsonb->>'bid' IS NOT NULL
        ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,bangumi_episode=excluded.bangumi_episode,air=excluded.air,verified_target=excluded.verified_target WHERE a.fingerprint<>excluded.fingerprint)
        SELECT id FROM saved")
        .bind::<Text,_>(&j.id).bind::<Text,_>(&j.claim).bind::<BigInt,_>(j.revision).bind::<Text,_>(id)
        .bind::<Text,_>(j.fields.to_string()).bind::<Text,_>(note).bind::<Text,_>(&thumbnail).bind::<Integer,_>(days).bind::<Text,_>(&j.provider).bind::<Text,_>(identification.to_string())
        .bind::<Nullable<Text>,_>(details.map(|v|v.to_string()))
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?
    } else {
        stale(pool, &j).await?;
        0
    };
    drop(translation_permit);
    if n > 0 {
        crate::storage::changed();
    }
    if n == 0
        && thumbnail != j.thumbnail
        && let Some(name) = thumbnail.strip_prefix("/images/catalog/")
        && name.ends_with(".webp")
        && !name.contains('/')
    {
        let _ = tokio::fs::remove_file(db::data().join("shared/images/catalog").join(name)).await;
    }
    Ok(true)
}

pub async fn worker(system: Arc<System>, shutdown: watch::Receiver<()>) {
    let mut workers = tokio::task::JoinSet::new();
    // Both queues use the same nonblocking PostgreSQL advisory lock. Avoid
    // treating contention between our own workers as an empty queue.
    let claim_gate = Arc::new(Mutex::new(()));
    for lane in 0..4 {
        let gate = claim_gate.clone();
        let system = system.clone();
        let mut stop = shutdown.clone();
        workers.spawn(async move {
            let mut delay = lane * 300;
            let mut manual_first = lane % 2 == 0;
            loop {
                tokio::select! {
                    biased;
                    _ = stop.changed() => break,
                    _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                }
                delay = if let Ok(pool) = system.ready().await
                    && stop.has_changed().is_ok()
                    && {
                        manual_first = !manual_first;
                        let mut claimed = false;
                        for manual in [manual_first, !manual_first] {
                            let result = if manual {
                                super::harvest::step(pool, &gate).await
                            } else {
                                refresh(pool, &gate).await
                            };
                            if matches!(result, Ok(true)) {
                                claimed = true;
                                break;
                            }
                            if result.is_err() {
                                tracing::warn!(manual, "元数据任务领取或提交失败");
                            }
                        }
                        claimed
                    } {
                    if playback::active() { 2000 } else { 10 }
                } else {
                    1500
                };
            }
        });
    }
    while workers.join_next().await.is_some() {}
}

#[cfg(test)]
mod tests;
