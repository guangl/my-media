// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use reqwest::Url;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Trailer,
    ThemeVideo,
    ThemeMusic,
    Extra,
}

#[derive(Serialize)]
pub(super) struct Link {
    pub(super) kind: Kind,
    pub(super) url: String,
    title: Option<String>,
    provider: Option<String>,
}

pub(super) fn web_url(value: &Value) -> Option<&str> {
    let text = value.as_str()?.trim();
    let url = Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(text)
}

pub(super) fn links(record: &Value) -> Vec<Link> {
    let mut seen = HashSet::new();
    let mut links = Vec::new();
    let fields = &record["fields"];
    let sources =
        list(&record["sources"]).map(|source| (&source["fields"], source["provider"].as_str()));
    for (fields, provider) in
        std::iter::once((fields, record["field_sources"]["videos"].as_str())).chain(sources)
    {
        let mut add = |kind, url: &str, title: Option<&str>, provider: Option<&str>| {
            if seen.insert((kind, url.to_owned())) {
                links.push(Link {
                    kind,
                    url: url.to_owned(),
                    title: title.map(str::to_owned),
                    provider: provider.map(str::to_owned),
                });
            }
        };
        for video in list(&fields["videos"]) {
            let Some(url) = web_url(&video["url"]) else {
                continue;
            };
            let kind = match video["type"].as_str() {
                Some("Trailer" | "Teaser") => Kind::Trailer,
                Some("Theme Video") => Kind::ThemeVideo,
                Some("Theme Music") => Kind::ThemeMusic,
                _ => Kind::Extra,
            };
            add(kind, url, video["name"].as_str(), provider);
        }
        for (kind, key) in [
            (Kind::Trailer, "trailer_url"),
            (Kind::ThemeVideo, "theme_video_url"),
            (Kind::ThemeMusic, "theme_music_url"),
            (Kind::Extra, "extra_url"),
        ] {
            if let Some(url) = web_url(&fields[key]) {
                add(
                    kind,
                    url,
                    None,
                    provider.or_else(|| record["field_sources"][key].as_str()),
                );
            }
        }
    }
    links
}
