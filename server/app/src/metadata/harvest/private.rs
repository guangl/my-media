use super::super::string;
use crate::db::{Result, invalid};
use crate::metadata::harvest::collect::Identifier;

#[cfg(debug_assertions)]
use super::fixture_port;
use super::{CLIENT, apply, folder, providers};
use metadata_providers::collect::make_lookup;
use metadata_providers::providers::media::MediaKind;
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path, sync::LazyLock};

// Keep private paths and filenames out of all provider requests.
pub(crate) fn private_intake_stem(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    Some(match private_code(path) {
        Some(code) if matches!(folder::private_number(stem), Ok(None)) => format!("{code} {stem}"),
        _ => private_flat_stem(stem).to_owned(),
    })
}

pub(crate) fn private_flat_stem(stem: &str) -> &str {
    static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        let quality = r"[48]k|(?:4320|2160|1440|1080|720|576|480)p";
        let date = r"(?:19|20)[0-9]{2}(?:[-.]?(?:0[1-9]|1[0-2])[-.]?(?:0[1-9]|[12][0-9]|3[01]))?";
        let tag = format!("(?:{quality}|{date})");
        Regex::new(&format!(
            r"(?i)(?:[-_. ]+{tag}|[-_. ]*(?:\[(?:{tag}|tmdbid=[0-9]+)\]|\({tag}\)))$"
        ))
        .unwrap()
    });
    let mut cleaned = folder::without_site(stem).trim_start_matches('@');
    while let Some(found) = SUFFIX.find(cleaned) {
        cleaned = &cleaned[..found.start()];
    }
    if matches!(folder::private_number(cleaned), Ok(Some(_))) {
        cleaned
    } else {
        stem
    }
}

/// A lookup outside the library may use only a standalone catalogue number.
/// Never fall back to the directory, a title or a partially parsed filename.
pub(crate) fn private_flat_number(stem: &str) -> Option<String> {
    if stem.starts_with('@') {
        return None;
    }
    let plain = private_flat_stem(stem);
    let code = folder::private_number(plain).ok()??;
    plain.eq_ignore_ascii_case(&code).then_some(code)
}

pub(crate) fn private_number_matches(stem: &str, code: &str) -> bool {
    matches!(folder::private_number(stem), Ok(Some(number)) if number == code)
}

pub(super) fn private_code(path: &Path) -> Option<String> {
    folder::private_number(path.file_stem()?.to_str()?)
        .ok()?
        .or_else(|| folder::private_number(path.parent()?.file_name()?.to_str()?).ok()?)
}

pub(crate) fn private_organized_stem(stem: &str) -> &str {
    let cleaned = folder::without_site(stem);
    if cleaned != stem && matches!(folder::private_number(cleaned), Ok(Some(_))) {
        cleaned
    } else {
        stem
    }
}

// Wide jackets contain front and back. Measure the usable front, not the full spread.
pub(super) fn front_width(width: usize, height: usize) -> usize {
    if width > height { width / 2 } else { width }
}

pub(super) fn jacket_url(number: &str) -> Option<String> {
    let (prefix, n) = number.split_once('-')?;
    if prefix.is_empty()
        || n.is_empty()
        || !prefix.chars().all(|c| c.is_ascii_alphabetic())
        || !n.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let id = format!("{}{n:0>5}", prefix.to_ascii_lowercase());
    Some(format!(
        "https://pics.dmm.co.jp/digital/video/{id}/{id}pl.jpg"
    ))
}

async fn private_poster(address: &str) -> Option<(usize, Vec<u8>)> {
    let url = reqwest::Url::parse(address).ok()?;
    if url.scheme() != "https"
        || !matches!(url.host_str()?, "pics.dmm.co.jp" | "www.javdatabase.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
    {
        return None;
    }
    #[cfg(debug_assertions)]
    let url = match fixture_port() {
        Some(port) => {
            reqwest::Url::parse(&format!("http://127.0.0.1:{port}/images{}", url.path())).ok()?
        }
        None => url,
    };
    let mut response = CLIENT.get(url).send().await.ok()?;
    const LIMIT: u64 = 8 * 1024 * 1024;
    if !response.status().is_success() || response.content_length().unwrap_or(0) > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > LIMIT as usize {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let dimensions = imagesize::blob_size(&bytes).ok()?;
    Some((front_width(dimensions.width, dimensions.height), bytes))
}

pub(super) fn private_summary(
    language: &str,
    translated: Option<&str>,
    fields: &Value,
    old: &Value,
) -> Option<String> {
    let previous = string(&old["summary"]);
    let raw = string(&fields["description"]);
    if language.starts_with("zh")
        && let Some(text) = [translated.unwrap_or_default(), &previous, &raw]
            .into_iter()
            .find(|s| super::super::chinese_text(s))
    {
        return Some(text.to_owned());
    }
    [
        string(&fields["description_original"]),
        string(&fields["description_ja"]),
        raw,
        previous,
    ]
    .into_iter()
    .find(|s| super::super::japanese(s) || super::super::chinese_text(s))
}

pub(in crate::metadata) async fn private_movie(
    path: &str,
    claim: &str,
    old: &Value,
    language: &str,
) -> Result<Option<(String, String, Value)>> {
    let Some(number) = private_code(Path::new(path)) else {
        return Ok(None);
    };
    let code = Identifier::parse(&number).map_err(|_| invalid("番号格式无效"))?;
    let sources = providers::av::collect(&CLIENT, &code).await;
    let localized_summary = sources.iter().find_map(|s| {
        s.data["chinese_metadata"]["description"]
            .as_str()
            .filter(|s| super::super::chinese_text(s))
            .map(str::to_owned)
    });
    let localized = sources.iter().find_map(|s| {
        s.data["chinese_metadata"]["title"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    });
    let result = make_lookup(MediaKind::Av, &code.formatted, None, sources)
        .map_err(|_| invalid("番号资料解析失败"))?;
    let mut data = apply::patch(&result.record, "", "");
    let fields = &result.record["fields"];
    // Compare counts per source. Joining names across languages would double-count
    // aliases, and taking the first source can turn a partial cast into a solo.
    if let Some(n) = result.record["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|source| {
            source["fields"]["actresses"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<HashSet<_>>()
                .len()
        })
        .max()
        .filter(|n| *n > 0)
    {
        data["performerCount"] = json!(n);
    }
    if let Some(original) = [
        &fields["title_original"],
        &fields["title_ja"],
        &old["original"],
    ]
    .into_iter()
    .map(string)
    .find(|s| !s.is_empty())
    {
        data["original"] = json!(original);
        data["title"] = json!(original);
    }
    if let Some(title) = localized.filter(|_| language.starts_with("zh")) {
        data["title"] = json!(title);
    }
    if language.starts_with("zh") || language.starts_with("ja") {
        let mut summary = private_summary(language, localized_summary.as_deref(), fields, old);
        if summary.is_none() {
            summary = providers::av::s1::summary(&CLIENT, &code, &result.record).await;
        }
        data["summary"] = json!(summary);
    }
    let previous = string(&old["poster"]);
    let mut poster = None;
    let mut preview = None;
    let (w, h) = crate::poster::cover_size(&previous).await;
    let mut best = front_width(w, h);
    let mut seen = HashSet::new();
    for address in [
        string(&data["poster"]),
        jacket_url(&number).unwrap_or_default(),
        string(&fields["poster_url"]),
        previous.clone(),
    ] {
        if address.is_empty() || !seen.insert(address.clone()) {
            continue;
        }
        let Some((width, bytes)) = private_poster(&address).await else {
            continue;
        };
        if (h > w && w >= 320) || width < best {
            continue;
        }
        if width >= 320 {
            poster = crate::poster::import_cover(bytes, claim).await;
            if poster.is_some() {
                break;
            }
        } else if width > best {
            best = width;
            preview = Some(bytes);
        }
    }
    if poster.is_none()
        && !crate::poster::is_poster(&previous)
        && let Some(bytes) = preview
    {
        poster = crate::poster::import_cover(bytes, claim).await;
    }
    data["poster"] = json!(poster);
    if string(&data["title"]).is_empty()
        && string(&data["summary"]).is_empty()
        && string(&data["actors"]).is_empty()
    {
        return Err(invalid("番号来源暂无有效资料"));
    }
    Ok(Some(("av".into(), number, data)))
}
