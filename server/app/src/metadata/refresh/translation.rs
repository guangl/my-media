use super::super::harvest::automatic;
use super::super::{chinese_field, chinese_text, string};
use crate::db;
use crate::db::TextRow;
use crate::subscriptions::prepare::cache;
use diesel::sql_query;
use diesel::sql_types::{Bool, Text};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{
    Job,
    policy::{core_text, ordinal, plausible_translation},
};
use tokio::sync::{Mutex, MutexGuard};

pub(super) fn enabled(var: &str, library: &str) -> bool {
    match std::env::var(var) {
        Ok(value) => library_enabled(&value, library),
        Err(std::env::VarError::NotPresent) => true,
        Err(std::env::VarError::NotUnicode(_)) => false,
    }
}

pub(super) fn library_enabled(value: &str, library: &str) -> bool {
    value
        .split(',')
        .map(str::trim)
        .any(|id| id == "*" || id == library)
}

pub(super) fn translation_inputs(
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
        let current = string(&fields[key]);
        if current.is_empty() || locks.iter().any(|k| k == key) {
            return None;
        }
        let raw = string(&source[key]);
        if key == "title"
            && source["_titleLocale"] == language
            && current == raw
            && plausible_translation(language, &current)
        {
            return None;
        }
        let text = if fields["_machine"][key] == current {
            let saved = string(&fields["_machineSource"][key]);
            // Reuse an accepted translation only for the same original and target.
            // Never send a previous translation as the original after a locale change.
            if fields["_machineTarget"][key] == language
                && plausible_translation(language, &current)
                && (raw.is_empty() || saved == raw)
            {
                return None;
            }
            if raw.is_empty() { saved } else { raw }
        } else if current == raw {
            raw
        } else {
            // The active field was edited outside this collection pass.
            return None;
        };
        let chinese = matches!(language, "zh" | "zh-CN" | "zh-Hans");
        (!text.is_empty()
            && !(chinese && (ordinal(&text) || chinese_text(&text) || chinese_field(source, key)))
            && !(key == "language"
                && text.len() <= 3
                && text.bytes().all(|c| c.is_ascii_alphabetic()))
            && text.chars().any(char::is_alphabetic))
        .then(|| (key.to_owned(), text))
    })
    .collect()
}

// An episode title or series description cannot establish this episode's plot.
pub(super) fn missing_fields(fields: &Value, locks: &[String], episode: bool) -> Vec<&'static str> {
    ["title", "summary", "genres", "tags", "episodeTitle"]
        .into_iter()
        .filter(|key| {
            (episode || !key.starts_with("episode"))
                && !locks.iter().any(|k| k == key)
                && string(&fields[key]).is_empty()
        })
        .collect()
}

pub(super) fn summary_sources(fields: &mut Value, source: &Value, locks: &[String]) {
    for (key, tag) in [
        ("summary", "_summarySource"),
        ("episodeSummary", "_episodeSummarySource"),
    ] {
        if locks.iter().any(|lock| lock == key)
            || (!source[tag].is_object() && !fields[tag].is_object())
        {
            continue;
        }
        let current = string(&fields[key]);
        let translated = !current.is_empty() && fields["_machine"][key] == current;
        let original = if translated {
            string(&fields["_machineSource"][key])
        } else {
            current
        };
        // Only update attribution when this refresh's text actually won the merge.
        if original.is_empty() || original != source[key] {
            continue;
        }
        if let Some(mut origin) = source[tag].as_object().cloned() {
            origin.insert("translated".into(), json!(translated));
            fields[tag] = Value::Object(origin);
        } else if let Some(fields) = fields.as_object_mut() {
            fields.remove(tag);
        }
    }
}

pub(super) async fn complete(pool: &db::Db, job: &mut Job, source: &Value) {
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

pub(super) fn apply_translations(
    fields: &mut Value,
    language: &str,
    originals: &BTreeMap<String, String>,
    translated: &BTreeMap<String, String>,
) -> bool {
    let mut pending = false;
    for (key, original) in originals {
        let Some(value) = translated
            .get(key)
            .filter(|v| plausible_translation(language, v) && !ordinal(v))
        else {
            // Names in credits can legitimately stay unchanged. Do not let a
            // failed title or synopsis disappear behind a complete episode.
            pending |= core_text(key);
            continue;
        };
        if value != original || fields[key] != *value {
            fields["_machineSource"][key] = json!(original);
            fields["_machineTarget"][key] = json!(language);
            fields["_machine"][key] = json!(value);
            fields[key] = json!(value);
        }
    }
    pending
}

pub(super) async fn translate(
    pool: &db::Db,
    job: &mut Job,
    id: &str,
    source: &Value,
) -> (Option<MutexGuard<'static, ()>>, bool) {
    if !enabled("MYMEDIA_AUTO_TRANSLATE_LIBRARIES", &job.library_id) {
        return (None, false);
    }
    let texts = translation_inputs(&job.fields, source, &job.locked, &job.language);
    if texts.is_empty() {
        return (None, false);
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
                .get_result::<TextRow>(&mut conn).await
        {
            reused = serde_json::from_str(&row.data).unwrap_or_default();
            reused.retain(|k,v| shared(k) && plausible_translation(&job.language,v) && !ordinal(v));
        }
    }
    if job.automatic {
        for (key, text) in &texts {
            if !reused.contains_key(key)
                && let Some(bytes) = cache::read(
                    &translated_key(&job.library_id, &job.language, key, text),
                    65536,
                )
                .await
                && let Ok(value) = String::from_utf8(bytes)
                && plausible_translation(&job.language, &value)
            {
                reused.insert(key.clone(), value);
            }
        }
    }
    let mut missing = texts.clone();
    missing.retain(|k, _| !reused.contains_key(k));
    if !missing.keys().any(|k| shared(k)) {
        permit = None;
    }
    let configured = if missing.is_empty() {
        true
    } else if let Some(values) = automatic::translate(
        &job.library_id,
        &job.language,
        &missing,
        job.public_translation && job.provider != "av",
    )
    .await
    {
        reused.extend(values);
        true
    } else {
        false
    };
    let pending = apply_translations(&mut job.fields, &job.language, &texts, &reused);
    (permit, configured && pending)
}

fn translated_key(library: &str, language: &str, key: &str, text: &str) -> String {
    format!("translation:{library}:{language}:{key}:{text}")
}

pub(super) async fn localize(w: &crate::subscriptions::prepare::Work, mut fields: Value) -> Value {
    if !enabled("MYMEDIA_AUTO_TRANSLATE_LIBRARIES", &w.library) {
        return fields;
    }
    let texts = translation_inputs(&fields, &fields, &[], &w.language);
    if texts.is_empty() {
        return fields;
    }
    if let Some(values) =
        automatic::translate(&w.library, &w.language, &texts, w.kind != "av").await
    {
        apply_translations(&mut fields, &w.language, &texts, &values);
        for (key, raw) in texts {
            if let Some(result) = fields["_machine"][&key].as_str() {
                let _ = cache::store(
                    &translated_key(&w.library, &w.language, &key, &raw),
                    result.as_bytes(),
                )
                .await;
            }
        }
    }
    fields
}
