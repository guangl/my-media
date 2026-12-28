//! Match only an exact video fingerprint. Never send library paths or media.
use super::{
    providers::{UNAVAILABLE, body, client},
    setting,
};
use crate::media::language;
use reqwest::{Client, Response, Url};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::SeekFrom,
    path::Path,
    time::{Duration, Instant},
    vec::IntoIter,
};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt},
    time::timeout,
};

const API: &str = "https://api.opensubtitles.com/api/v1";
const BAD: &str = "OpenSubtitles 请求失败或返回无效";
const BLOCK: usize = 65536;

pub(super) async fn fingerprint(path: &Path) -> Work<Option<(String, u64)>> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .map_err(|_| BAD)?;
    let meta = file.metadata().await.map_err(|_| BAD)?;
    let size = meta.len();
    if !meta.is_file() || size < 2 * BLOCK as u64 {
        return Ok(None);
    }
    let mut sum = size;
    let mut buf = vec![0; BLOCK];
    for pos in [0, size - BLOCK as u64] {
        file.seek(SeekFrom::Start(pos)).await.map_err(|_| BAD)?;
        file.read_exact(&mut buf).await.map_err(|_| BAD)?;
        for word in buf.as_chunks::<8>().0 {
            sum = sum.wrapping_add(u64::from_le_bytes(*word));
        }
    }
    Ok(Some((format!("{sum:016x}"), size)))
}

const AGENT: &str = concat!("MyMedia v", env!("CARGO_PKG_VERSION"));
const MAX_DOWNLOADS: usize = 3;

pub(super) struct Candidate {
    pub(super) id: u64,
    pub(super) label: String,
    pub(super) matched: bool,
}

pub(super) fn candidates(reply: &Value, locale: &str, allow_foreign: bool) -> Vec<Candidate> {
    let languages = [
        "ja", "en", "ko", "fr", "es", "de", "zh-cn", "zh", "zh-tw", "it", "pt", "pt-br", "ru",
        "th", "hi",
    ];
    let mut ranked: Vec<_> = reply["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let attr = &item["attributes"];
            if attr["moviehash_match"] != true
                || attr["foreign_parts_only"] == true
                || attr["machine_translated"] == true
                || attr["ai_translated"] == true
            {
                return None;
            }
            let tag = attr["language"].as_str()?;
            if language::tag(tag).is_empty() {
                return None;
            }
            let rank = if tag.eq_ignore_ascii_case(locale) {
                0
            } else if language::matches(tag, locale) {
                1
            } else if language::chinese(locale) && language::chinese(tag) {
                2
            } else if allow_foreign {
                3 + languages
                    .iter()
                    .position(|lang| tag.eq_ignore_ascii_case(lang))?
            } else {
                return None;
            };
            let [file] = attr["files"].as_array()?.as_slice() else {
                return None;
            };
            let id = file["file_id"].as_u64().filter(|id| *id > 0)?;
            Some((rank, attr["hearing_impaired"] == true, id, tag))
        })
        .collect();
    ranked.sort_by_key(|&(rank, hearing, _, _)| (rank, hearing));
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter(|(_, _, id, _)| seen.insert(*id))
        .take(MAX_DOWNLOADS)
        .map(|(rank, _, id, label)| Candidate {
            id,
            label: label.into(),
            matched: rank < 3,
        })
        .collect()
}

#[cfg(test)]
pub(super) fn candidate(reply: &Value, locale: &str) -> Option<(u64, bool)> {
    candidates(reply, locale, true)
        .first()
        .map(|row| (row.id, row.matched))
}

pub(super) fn trusted(link: &Url) -> bool {
    link.scheme() == "https"
        && link.port().is_none()
        && link.username().is_empty()
        && link.password().is_none()
        && link.host_str().is_some_and(|h| {
            ["opensubtitles.com", "opensubtitles.org"]
                .iter()
                .any(|domain| h == *domain || h.ends_with(&format!(".{domain}")))
        })
}

// A lookup performs a single hash query. Reserve at most three download
// credits, lazily, so a validated first choice never spends the others.
pub(super) struct Search {
    http: Client,
    key: String,
    downloads: Downloads,
}

pub(super) struct Downloads {
    choices: IntoIter<Candidate>,
    remaining: Duration,
}

async fn response_bytes(response: Response) -> Work<Vec<u8>> {
    if response.status().is_server_error()
        || matches!(response.status().as_u16(), 401 | 403 | 406 | 408 | 429)
    {
        return Err(UNAVAILABLE);
    }
    body(response).await
}

impl Search {
    pub(super) async fn new(path: &Path, locale: &str, allow_foreign: bool) -> Work<Option<Self>> {
        let Some(key) = setting("MYMEDIA_OPENSUBTITLES_API_KEY") else {
            return Ok(None);
        };
        let Some((hash, size)) = fingerprint(path).await? else {
            return Ok(None);
        };
        let http = client()?;
        let response = http
            .get(format!("{API}/subtitles"))
            .header("Api-Key", &key)
            .header("User-Agent", AGENT)
            .query(&[("moviebytesize", size.to_string()), ("moviehash", hash)])
            .timeout(Duration::from_secs(12))
            .send()
            .await
            .map_err(|_| UNAVAILABLE)?;
        let reply: Value =
            serde_json::from_slice(&response_bytes(response).await?).map_err(|_| BAD)?;
        let downloads = Downloads::new(&reply, locale, allow_foreign);
        Ok(Some(Self {
            http,
            key,
            downloads,
        }))
    }

    pub(super) async fn next(&mut self) -> Option<Work<(Candidate, Vec<Cue>)>> {
        let http = &self.http;
        let key = &self.key;
        self.downloads
            .next(async |id| download(http, key, id).await)
            .await
    }
}

// Keep the quota policy independent from credentials and transport.
impl Downloads {
    pub(super) fn new(reply: &Value, locale: &str, allow_foreign: bool) -> Self {
        Self {
            choices: candidates(reply, locale, allow_foreign).into_iter(),
            remaining: Duration::from_secs(30),
        }
    }

    pub(super) async fn next(
        &mut self,
        fetch: impl AsyncFnOnce(u64) -> Work<Vec<u8>>,
    ) -> Option<Work<(Candidate, Vec<Cue>)>> {
        if self.remaining.is_zero() {
            return None;
        }
        let choice = self.choices.next()?;
        let start = Instant::now();
        let result = timeout(self.remaining, fetch(choice.id))
            .await
            .unwrap_or(Err(UNAVAILABLE))
            .and_then(|bytes| srt::parse(&bytes));
        // Never retry an ambiguous ticket POST or keep spending a refused quota.
        self.remaining = if matches!(result, Err(UNAVAILABLE)) {
            Duration::ZERO
        } else {
            self.remaining.saturating_sub(start.elapsed())
        };
        Some(result.map(|cues| (choice, cues)))
    }
}

async fn download(http: &Client, key: &str, id: u64) -> Work<Vec<u8>> {
    let response = http
        .post(format!("{API}/download"))
        .header("Api-Key", key)
        .header("User-Agent", AGENT)
        .json(&json!({"file_id":id,"sub_format":"srt"}))
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|_| UNAVAILABLE)?;
    let reply: Value = serde_json::from_slice(&response_bytes(response).await?).map_err(|_| BAD)?;
    let link = Url::parse(reply["link"].as_str().ok_or(BAD)?).map_err(|_| BAD)?;
    if !trusted(&link) {
        return Err(BAD);
    }
    // The file host receives no API key. Redirects are disabled on this client.
    let response = http
        .get(link)
        .timeout(Duration::from_secs(12))
        .header("User-Agent", AGENT)
        .send()
        .await
        .map_err(|_| BAD)?;
    if response.status().as_u16() == 429 {
        return Err(UNAVAILABLE);
    }
    body(response).await
}
