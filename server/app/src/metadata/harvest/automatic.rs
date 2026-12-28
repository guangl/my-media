use super::{CLIENT, collect::localization::LanguageSettings, endpoint};
use crate::{infrastructure::db, metadata::reuse};
pub(in crate::metadata) use metadata_providers::resolution::Choice;
use metadata_providers::{
    localization::{Texts, Translations},
    source::Candidate,
};
use serde_json::Value;
use std::sync::LazyLock;

pub(in crate::metadata) async fn suggest(
    library: &str,
    title: &str,
    year: &str,
    movie: bool,
    sources: Vec<(&str, Vec<Candidate>)>,
) -> Option<Choice> {
    endpoint()
        .ok()??
        .resolve_candidates(library, title, year, movie, sources)
        .await
}

pub(in crate::metadata) async fn translate(
    library: &str,
    language: &str,
    texts: &Texts,
    allow_standby: bool,
) -> Option<Texts> {
    static PUBLIC: LazyLock<LanguageSettings> =
        LazyLock::new(|| LanguageSettings::with_automatic_fallback(true));
    static PRIVATE: LazyLock<LanguageSettings> = LazyLock::new(LanguageSettings::new);
    let settings = if allow_standby { &PUBLIC } else { &PRIVATE };
    if !settings.can_translate() {
        return None;
    }
    Some(
        settings
            .localize(
                &CLIENT,
                library,
                &[language.to_owned()],
                texts,
                &Translations::new(),
                &Translations::new(),
            )
            .await
            .remove(language)
            .unwrap_or_default(),
    )
}

pub(in crate::metadata) async fn complete_fields(
    pool: &db::Db,
    library: &str,
    evidence: Value,
    missing: &[&str],
    language: &str,
) -> Option<Value> {
    let completion = endpoint()
        .ok()??
        .lookup_fields(library, evidence, missing, language);
    let key = completion.key();
    // Share a failed attempt for one minute. Only valid answers reach persistent storage.
    let text = reuse::recent(key, async {
        if let Some(value) = reuse::read(pool, key).await {
            return Ok::<_, ()>(Some(value.to_string()));
        }
        let result = completion.execute().await;
        if let Some(value) = &result {
            reuse::write(pool, key, value).await;
        }
        Ok(result.map(|value| value.to_string()))
    })
    .await
    .ok()??;
    serde_json::from_str(&text).ok()
}
