// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use serde_json::{Value, json};

use super::{LanguageSettings, Texts, Translations, language_base, normalize_locale, text};
use metadata_providers::collect::LookupResponse;
use reqwest::Client;

fn copy_text(fields: &mut Texts, key: &str, value: &Value) {
    if let Some(value) = text(value) {
        fields.insert(key.to_owned(), value.to_owned());
    }
}

fn catalog_text<'a>(
    translations: &'a [Value],
    key: &str,
    preferred: impl Fn(&Value) -> bool,
) -> Option<&'a str> {
    translations
        .iter()
        .filter(|entry| preferred(entry))
        .find_map(|entry| text(&entry["data"][key]))
}

fn fill_missing_tmdb_text(record: &mut Value) {
    let is_series = record["media_type"] == "series";
    if let Some(source) = record["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|source| source["provider"] == "TMDB")
    {
        let data = &source["data"];
        let Some(translations) = data["translations"]["translations"].as_array() else {
            return;
        };
        let mut fallback = Texts::new();
        for (field, key) in [
            ("title", if is_series { "name" } else { "title" }),
            ("description", "overview"),
            ("tagline", "tagline"),
        ] {
            if text(&record["fields"][field]).is_some() {
                continue;
            }
            if let Some(value) = catalog_text(translations, key, |entry| {
                entry["iso_639_1"] == data["original_language"]
            })
            .or_else(|| catalog_text(translations, key, |entry| entry["iso_639_1"] == "en"))
            .or_else(|| catalog_text(translations, key, |_| true))
            {
                fallback.insert(field.to_owned(), value.to_owned());
            }
        }
        for (field, value) in fallback {
            record["fields"][&field] = json!(value);
            record["field_sources"][&field] = json!("TMDB");
        }
    }
}

fn official_catalog(record: &Value, targets: &[String]) -> (Translations, Translations) {
    let mut official = Translations::new();
    let mut origins = Translations::new();
    let mut insert = |target: &str, field: &str, value: &str, origin: &str| {
        let fields = official.entry(target.to_owned()).or_default();
        if !fields.contains_key(field) {
            fields.insert(field.to_owned(), value.to_owned());
            origins
                .entry(target.to_owned())
                .or_default()
                .insert(field.to_owned(), origin.to_owned());
        }
    };
    let is_episode = record["scope"] == "episode";
    for source in record["sources"].as_array().into_iter().flatten() {
        if source["provider"] == "TMDB" {
            let data = &source["data"];
            let catalog = if is_episode { &data["episode"] } else { data };
            let translations = catalog["translations"]["translations"].as_array();
            for target in targets {
                let mut entries = translations
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| {
                        let lang = text(&entry["iso_639_1"])?;
                        let region = text(&entry["iso_3166_1"]);
                        let tag =
                            normalize_locale(&region.map_or_else(
                                || lang.to_owned(),
                                |region| format!("{lang}-{region}"),
                            ))?;
                        let base = language_base(target);
                        let rank = if &tag == target {
                            0
                        } else if base != "zh" && language_base(&tag) == base {
                            1
                        } else {
                            return None;
                        };
                        Some((rank, &entry["data"]))
                    })
                    .collect::<Vec<_>>();
                entries.sort_by_key(|(rank, _)| *rank);
                for (field, key) in [
                    (
                        "title",
                        if record["media_type"] == "series" {
                            "name"
                        } else {
                            "title"
                        },
                    ),
                    ("description", "overview"),
                    ("tagline", "tagline"),
                ] {
                    if is_episode && (field != "description") {
                        continue;
                    }
                    if let Some(value) = entries.iter().find_map(|(_, data)| text(&data[key])) {
                        insert(target, field, value, "TMDB");
                    }
                }
            }
        }
    }
    if let Some(bangumi) = record["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|source| source["provider"] == "Bangumi")
    {
        let subject = &bangumi["data"]["subject"];
        let fields = &record["fields"];
        for target in targets {
            if is_episode {
                if target == "zh-CN"
                    && bangumi["data"]["overview_language"] == "zh"
                    && let Some(description) = text(&bangumi["fields"]["description"])
                {
                    insert(target, "description", description, "Bangumi");
                }
                continue;
            }
            let title_key = if target == "zh-CN" {
                "name_cn"
            } else if fields["original_languages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|language| language == language_base(target) && language != "zh")
            {
                "name"
            } else {
                continue;
            };
            if let Some(title) = text(&subject[title_key]) {
                insert(target, "title", title, "Bangumi");
            }
            if record["field_sources"]["episodes"] == "Bangumi" {
                let key = if title_key == "name_cn" {
                    "title_cn"
                } else {
                    "title_original"
                };
                for (index, episode) in fields["episodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    if let Some(title) = text(&episode[key]) {
                        insert(target, &format!("episodes/{index}/title"), title, "Bangumi");
                    }
                }
            }
        }
    }
    if let Some(wiki) = record["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|source| source["provider"] == "Wikidata")
    {
        let entity = &wiki["data"]["entity"];
        for target in targets {
            let locale = target.to_ascii_lowercase();
            let base = language_base(&locale);
            let codes: &[&str] = match locale.as_str() {
                "zh-cn" => &["zh-cn", "zh-hans"],
                "zh-tw" => &["zh-tw", "zh-hant"],
                "zh-hk" => &["zh-hk", "zh-hant"],
                _ => &[&locale, base],
            };
            for (field, key) in [("title", "labels"), ("description", "descriptions")] {
                if let Some(value) = codes
                    .iter()
                    .find_map(|code| text(&entity[key][code]["value"]))
                {
                    insert(target, field, value, "Wikidata");
                }
            }
        }
    }
    let fields = &record["fields"];
    if record["media_type"] == "av" {
        let javdb = record["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|source| source["provider"] == "JavDB");
        for target in targets {
            if language_base(target) == "zh"
                && let Some(javdb) = javdb
            {
                let editions = javdb["data"]["alternate_editions"].as_array();
                for field in ["title", "description"] {
                    if let Some(value) = std::iter::once(javdb)
                        .chain(editions.into_iter().flatten())
                        .find_map(|source| text(&source["data"]["chinese_metadata"][field]))
                    {
                        insert(target, field, value, "JavDB");
                    }
                }
            }
            if let Some(key) = match language_base(target) {
                "ja" => Some("title_ja"),
                "en" => Some("title_en"),
                _ => None,
            } && let Some(value) = text(&fields[key])
            {
                let source = text(&record["field_sources"][key]).unwrap_or("原始资料");
                insert(target, "title", value, source);
            }
        }
    }
    (official, origins)
}

impl LanguageSettings {
    pub(in crate::metadata::harvest::collect) async fn localize_lookup(
        &self,
        client: &Client,
        mut response: LookupResponse,
        targets: Vec<String>,
    ) -> LookupResponse {
        if !response.has_fields() {
            return response;
        }
        fill_missing_tmdb_text(&mut response.record);
        let fields = &response.record["fields"];
        let mut texts = Texts::new();
        for key in ["title", "description", "tagline"] {
            copy_text(&mut texts, key, &fields[key]);
        }
        if !texts.contains_key("title") {
            for key in ["title_ja", "title_original", "title_en", "title_site"] {
                if let Some(title) = text(&fields[key]) {
                    texts.insert("title".into(), title.to_owned());
                    break;
                }
            }
        }
        for (index, episode) in fields["episodes"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            for field in ["title", "description"] {
                copy_text(
                    &mut texts,
                    &format!("episodes/{index}/{field}"),
                    &episode[field],
                );
            }
        }
        let (official, origins) = official_catalog(&response.record, &targets);
        let variants = self
            .localize(
                client,
                "manual",
                &targets,
                &texts,
                &official,
                &Translations::new(),
            )
            .await;
        if let Some(fields) = variants.get(&targets[0]) {
            for (key, value) in fields {
                if key.starts_with("episodes/") {
                    if let Some(field) = response.record.pointer_mut(&format!("/fields/{key}")) {
                        *field = json!(value);
                    }
                } else {
                    if let Some(source) = official
                        .get(&targets[0])
                        .and_then(|fields| fields.get(key))
                        .and_then(|_| origins.get(&targets[0]).and_then(|fields| fields.get(key)))
                    {
                        response.record["field_sources"][key] = json!(source);
                    } else if texts.get(key) != Some(value) {
                        response.record["field_sources"][key] = json!("元数据翻译");
                    }
                    response.record["fields"][key] = json!(value);
                }
            }
        }
        let mut provenance = origins;
        for (lang, values) in &variants {
            for (key, val) in values {
                provenance
                    .entry(lang.clone())
                    .or_default()
                    .entry(key.clone())
                    .or_insert_with(|| {
                        if texts.get(key) == Some(val) {
                            text(&response.record["field_sources"][key])
                                .unwrap_or("原始资料")
                                .to_owned()
                        } else {
                            "元数据翻译".to_owned()
                        }
                    });
            }
        }
        response.record["localized_sources"] = json!(provenance);
        response.record["metadata_languages"] = json!(targets);
        response.record["localized_metadata"] = json!(variants);
        response
    }
}
