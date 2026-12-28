//! Resolve only explicit film links. The primary ID remains the subscription
//! and catalog identity. A secondary response can supply fields, never a match.
use super::super::{Source, chinese_field, source::collector::normalized_title, string};
use super::policy::combine;
use crate::{db::Db, providers::valid_id};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::time::timeout;

fn same_name(a: &Value, b: &Value) -> bool {
    let normalized = |v: &Value| normalized_title(&string(v));
    ["title", "original"].iter().any(|k| {
        let title = normalized(&a[k]);
        !title.is_empty()
            && ["title", "original"]
                .iter()
                .any(|other| normalized(&b[other]) == title)
    })
}

pub(super) fn merge_link(
    fields: &mut Value,
    other: &Value,
    provider: &str,
    id: &str,
    lang: &str,
) -> bool {
    let wiki = string(&fields["wikidata"]);
    let back = string(&other["wikidata"]);
    if other["_movieId"] != id
        || wiki.is_empty()
        || (!back.is_empty() && back != wiki)
        || (!same_name(fields, other)
            && back != wiki
            && (string(&fields["imdb"]).is_empty() || fields["imdb"] != other["imdb"]))
    {
        return false;
    }
    let previous = fields.clone();
    if !combine(fields, other, provider, lang, false) {
        return false;
    }
    // A one-line Wikidata description classifies the work but is not its plot.
    let plot = string(&other["summary"]);
    if previous["_brief"] == true
        && plot.chars().count() > string(&previous["summary"]).chars().count()
        && (!lang.starts_with("zh")
            || !chinese_field(&previous, "summary")
            || chinese_field(other, "summary"))
    {
        fields["summary"] = other["summary"].clone();
    }
    if fields["summary"] != previous["summary"] {
        fields["_linkedPlot"] = json!(true);
        if previous["_brief"] == true {
            fields["_briefSource"] = previous["summary"].clone();
        }
        fields["_brief"] = json!(false);
    }
    if provider == "tmdb" && other["_credits"].is_array() {
        fields["_credits"] = other["_credits"].clone();
    }
    if provider == "bangumi" {
        fields["bangumiId"] = json!(id);
    }
    true
}

pub(super) fn missing(fields: &Value) -> bool {
    fields["_brief"] == true
        || ["summary", "poster"]
            .iter()
            .any(|k| string(&fields[k]).is_empty())
}

pub(super) async fn enrich(
    pool: &Db,
    library: &str,
    language: &str,
    provider: &str,
    id: &str,
    fields: &mut Value,
    force: bool,
) {
    if !matches!(provider, "wikidata" | "tmdb") || fields["_movieResolved"] == true {
        return;
    }
    let load = |name, key: String| async move {
        if !valid_id(name, &key) {
            return None;
        }
        timeout(Duration::from_secs(8), async {
            let mut src = Source::load(pool, name, language, "movie".into())
                .await
                .ok()?;
            src.batch = Some((library.to_owned(), Instant::now()));
            if let Some((_, bypass)) = &mut src.cache {
                *bypass = force;
            }
            src.detail(&key, "", "", "").await.ok()
        })
        .await
        .ok()
        .flatten()
    };
    if provider == "tmdb" {
        if !missing(fields) || fields["_movieId"] != id {
            return;
        }
        let wiki = string(&fields["wikidata"]);
        let Some(linked) = load("wikidata", wiki).await else {
            return;
        };
        if linked["_movieLinks"]["tmdb"] != id
            || !combine(fields, &linked, "wikidata", language, false)
        {
            return;
        }
        fields["_movieLinks"] = linked["_movieLinks"].clone();
        if fields["summary"] == linked["summary"] {
            fields["_brief"] = linked["_brief"].clone();
        }
    } else if fields["wikidata"] == id {
        let key = string(&fields["_movieLinks"]["tmdb"]);
        if let Some(other) = load("tmdb", key.clone()).await {
            merge_link(fields, &other, "tmdb", &key, language);
        }
    } else {
        return;
    }
    if missing(fields) {
        let key = string(&fields["_movieLinks"]["bangumi"]);
        if let Some(other) = load("bangumi", key.clone()).await {
            merge_link(fields, &other, "bangumi", &key, language);
        }
    }
    if !missing(fields) {
        fields["_movieResolved"] = json!(true);
    }
}
