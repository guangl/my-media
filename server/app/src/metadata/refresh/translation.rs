use super::super::harvest::automatic;
use crate::infrastructure::db;
use crate::infrastructure::db::ValueRow;
use crate::library::prefetch::cache;
use diesel::sql_query;
use diesel::sql_types::{Bool, Text};
use diesel_async::RunQueryDsl;
use futures_util::TryStreamExt;
use metadata_providers::{
    localization::Texts,
    refresh::{
        Job,
        translation::{
            acceptable, allow_standby, apply_translations, reusable, shareable, translation_inputs,
        },
    },
};
use serde_json::Value;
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

// Keep the first translator's permit until its catalogue write commits. A sibling
// then reads the accepted translations, without holding a DB connection over HTTP.
static TRANSLATORS: [Mutex<()>; 256] = [const { Mutex::const_new(()) }; 256];

pub(super) async fn translate(
    pool: &db::Db,
    job: &mut Job,
    id: &str,
    source: &Value,
) -> (Option<MutexGuard<'static, ()>>, bool) {
    if !enabled("MYMEDIA_AUTO_TRANSLATE_LIBRARIES", &job.library_id) {
        return (None, false);
    }
    translate_fields(&Library(pool), job, id, source).await
}

struct Library<'a>(&'a db::Db);
impl TranslationIo for Library<'_> {
    type Permit = MutexGuard<'static, ()>;
    async fn lock(&self, job: &Job, id: &str) -> Self::Permit {
        let digest = blake3::hash(format!("{}:{}:{id}", job.library_id, job.provider).as_bytes());
        TRANSLATORS[digest.as_bytes()[0] as usize].lock().await
    }
    async fn previous(&self, job: &Job, id: &str, texts: &Texts, candidates: &mut Candidates<'_>) {
        let mut query = sql_query(db::values(
                "WITH texts(key,value) AS (VALUES ($6::text, $7::text))
                SELECT t.key,tr.translated AS value,t.key=ANY(c.locked) AS locked,
                CASE t.key
                    WHEN 'title' THEN c.meta_title WHEN 'aliases' THEN c.meta_aliases
                    WHEN 'summary' THEN c.meta_summary WHEN 'country' THEN c.meta_country
                    WHEN 'language' THEN c.meta_language WHEN 'genres' THEN c.meta_genres
                    WHEN 'tags' THEN c.meta_tags WHEN 'companies' THEN c.meta_companies
                    WHEN 'movieSeries' THEN c.meta_movie_series WHEN 'distributors' THEN c.meta_distributors
                    WHEN 'actors' THEN c.meta_actors WHEN 'directors' THEN c.meta_directors
                    WHEN 'voices' THEN c.meta_voices WHEN 'characters' THEN c.meta_characters
                    WHEN 'status' THEN c.meta_status END AS current_text
                FROM mymedia.catalog_item c CROSS JOIN texts t
                JOIN mymedia.catalog_translation tr ON tr.item_id=c.id AND tr.field=t.key
                WHERE c.library_id=$1::uuid AND c.provider=$2 AND c.external_id=$3
                AND NOT c.removed AND (c.episode<>'')=$5
                AND tr.source_text=t.value AND tr.target_language=$4
                ORDER BY t.key,c.refreshed_at DESC NULLS LAST,c.id",5,&["text","text"],texts.len()))
            .bind::<Text, _>(&job.library_id)
            .bind::<Text, _>(&job.provider)
            .bind::<Text, _>(id)
            .bind::<Text, _>(&job.language)
            .bind::<Bool, _>(!job.episode.is_empty())
            .into_boxed::<diesel::pg::Pg>();
        for (key, value) in texts {
            query = query
                .bind::<Text, _>(key.as_str())
                .bind::<Text, _>(value.as_str());
        }
        if let Ok(mut conn) = db::connection(self.0).await
            && let Ok(mut rows) = query.load_stream::<ValueRow>(&mut *conn).await
        {
            while let Ok(Some(row)) = rows.try_next().await {
                if let (Some(k), Some(v)) = (row.data["key"].as_str(), row.data["value"].as_str()) {
                    candidates.consider(
                        k,
                        v,
                        row.data["current_text"].as_str(),
                        row.data["locked"].as_bool().unwrap_or(true),
                    );
                }
            }
        }
    }
    async fn cached(&self, job: &Job, key: &str, text: &str) -> Option<String> {
        let bytes = cache::read(
            &translated_key(&job.library_id, &job.language, key, text),
            65536,
        )
        .await?;
        String::from_utf8(bytes).ok()
    }
    async fn translate(&self, job: &Job, texts: &Texts, standby: bool) -> Option<Texts> {
        automatic::translate(&job.library_id, &job.language, texts, standby).await
    }
}

fn translated_key(library: &str, language: &str, key: &str, text: &str) -> String {
    format!("translation:{library}:{language}:{key}:{text}")
}

pub(super) async fn localize(w: &crate::library::prefetch::Work, fields: Value) -> (Value, bool) {
    let plan = Preview::new(fields, &w.language);
    let result =
        if enabled("MYMEDIA_AUTO_TRANSLATE_LIBRARIES", &w.library) && !plan.texts.is_empty() {
            automatic::translate(
                &w.library,
                &w.language,
                &plan.texts,
                allow_standby(true, &w.kind),
            )
            .await
        } else {
            None
        };
    let (fields, complete, accepted) = plan.finish(result);
    for (key, raw, value) in accepted {
        let _ = cache::store(
            &translated_key(&w.library, &w.language, &key, &raw),
            value.as_bytes(),
        )
        .await;
    }
    (fields, complete)
}

/// Feed rows newest first. A rejected translation must not shadow older evidence.
struct Candidates<'a> {
    language: &'a str,
    values: Texts,
}

impl Candidates<'_> {
    fn consider(&mut self, key: &str, translated: &str, current: Option<&str>, locked: bool) {
        if !locked
            && current == Some(translated)
            && !self.values.contains_key(key)
            && reusable(self.language, key, translated)
        {
            self.values.insert(key.into(), translated.into());
        }
    }
}

/// The caller holds the permit through publication. A previous translation must
/// have the same work, original text and target language.
trait TranslationIo: Sync {
    type Permit: Send;
    fn lock(&self, job: &Job, id: &str) -> impl Future<Output = Self::Permit> + Send;
    fn previous(
        &self,
        job: &Job,
        id: &str,
        texts: &Texts,
        candidates: &mut Candidates<'_>,
    ) -> impl Future<Output = ()> + Send;
    fn cached(
        &self,
        job: &Job,
        key: &str,
        text: &str,
    ) -> impl Future<Output = Option<String>> + Send;
    fn translate(
        &self,
        job: &Job,
        texts: &Texts,
        standby: bool,
    ) -> impl Future<Output = Option<Texts>> + Send;
}

async fn translate_fields<T: TranslationIo>(
    io: &T,
    job: &mut Job,
    id: &str,
    source: &Value,
) -> (Option<T::Permit>, bool) {
    let mut missing = translation_inputs(&job.fields, source, &job.locked, &job.language);
    let mut previous = Candidates {
        language: &job.language,
        values: Texts::new(),
    };
    let mut permit = None;
    if job.share_translations(id, &missing) {
        permit = Some(io.lock(job, id).await);
        io.previous(job, id, &missing, &mut previous).await;
    }
    let mut values = previous.values;
    if job.automatic {
        for (key, text) in &missing {
            if !values.contains_key(key)
                && let Some(value) = io.cached(job, key, text).await
                && acceptable(&job.language, &value)
            {
                values.insert(key.clone(), value);
            }
        }
    }
    let originals = missing.clone();
    missing.retain(|k, _| !values.contains_key(k));
    if !missing.keys().any(|k| shareable(k)) {
        permit = None;
    }
    let configured = if missing.is_empty() {
        true
    } else if let Some(reply) = io
        .translate(
            job,
            &missing,
            allow_standby(job.public_translation, &job.provider),
        )
        .await
    {
        values.extend(
            reply
                .into_iter()
                .filter(|(key, _)| missing.contains_key(key)),
        );
        true
    } else {
        false
    };
    let pending = apply_translations(&mut job.fields, &job.language, &originals, &values);
    (permit, configured && pending)
}

struct Preview<'a> {
    fields: Value,
    language: &'a str,
    texts: Texts,
}

impl<'a> Preview<'a> {
    fn new(fields: Value, language: &'a str) -> Self {
        let texts = translation_inputs(&fields, &fields, &[], language);
        Self {
            fields,
            language,
            texts,
        }
    }

    /// Return only accepted results for the caller's per-field cache.
    fn finish(mut self, result: Option<Texts>) -> (Value, bool, Vec<(String, String, String)>) {
        let mut accepted = Vec::new();
        if let Some(values) = result {
            apply_translations(&mut self.fields, self.language, &self.texts, &values);
            for (key, raw) in &self.texts {
                if let Some(value) = self.fields["_machine"][key].as_str()
                    && self.fields["_machineSource"][key] == *raw
                    && self.fields["_machineTarget"][key] == self.language
                    && self.fields[key] == value
                    && values.get(key).is_some_and(|s| s == value)
                {
                    accepted.push((key.clone(), raw.clone(), value.to_owned()));
                }
            }
        }
        let complete = accepted.len() == self.texts.len();
        (self.fields, complete, accepted)
    }
}

#[cfg(test)]
#[path = "../../../../tests/app/metadata/refresh/translation/tests.rs"]
mod tests;
