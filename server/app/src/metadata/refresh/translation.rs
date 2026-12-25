use super::super::harvest::automatic;
use super::super::{chinese_field, chinese_text, string};
use crate::db;
use crate::db::TextRow;
use diesel::sql_query;
use diesel::sql_types::{Bool, Text};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{Job, policy::ordinal};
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
                    || (source["_zh"][key] == true && !super::super::foreign_script(&text))))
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

pub(super) async fn translate(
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
                .get_result::<TextRow>(&mut conn).await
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
