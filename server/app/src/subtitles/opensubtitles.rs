//! Match only an exact video fingerprint. Never send library paths or media.
use super::{
    providers::{body, client},
    setting,
};
use crate::media::language;
use reqwest::Url;
use serde_json::{Value, json};
use std::{io::SeekFrom, path::Path};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt},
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

pub(super) fn candidate(reply: &Value, locale: &str) -> Option<(u64, bool)> {
    let languages = [
        "ja", "en", "ko", "fr", "es", "de", "zh-cn", "zh", "zh-tw", "it", "pt", "pt-br", "ru",
        "th", "hi",
    ];
    reply["data"]
        .as_array()?
        .iter()
        .filter_map(|item| {
            let attr = &item["attributes"];
            if attr["moviehash_match"] != true
                || attr["foreign_parts_only"] == true
                || attr["machine_translated"] == true
            {
                return None;
            }
            let tag = attr["language"].as_str()?;
            let rank = if tag.eq_ignore_ascii_case(locale) {
                0
            } else if language::matches(tag, locale) {
                1
            } else if language::chinese(locale) && language::chinese(tag) {
                2
            } else {
                3 + languages.iter().position(|lang| *lang == tag)?
            };
            let [file] = attr["files"].as_array()?.as_slice() else {
                return None;
            };
            Some((rank, file["file_id"].as_u64()?))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(rank, id)| (id, rank < 3))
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

pub(super) async fn download(
    path: &Path,
    locale: &str,
    allow_foreign: bool,
) -> Work<Option<(Vec<Cue>, bool)>> {
    let Some(key) = setting("MYMEDIA_OPENSUBTITLES_API_KEY") else {
        return Ok(None);
    };
    let Some((hash, size)) = fingerprint(path).await? else {
        return Ok(None);
    };
    let http = client()?;
    let agent = concat!("MyMedia v", env!("CARGO_PKG_VERSION"));
    let response = http
        .get(format!("{API}/subtitles"))
        .header("Api-Key", &key)
        .header("User-Agent", agent)
        .query(&[("moviebytesize", size.to_string()), ("moviehash", hash)])
        .send()
        .await
        .map_err(|_| BAD)?;
    let reply: Value = serde_json::from_slice(&body(response).await?).map_err(|_| BAD)?;
    let Some((id, matched)) = candidate(&reply, locale) else {
        return Ok(None);
    };
    if !matched && !allow_foreign {
        return Ok(None);
    }
    let response = http
        .post(format!("{API}/download"))
        .header("Api-Key", &key)
        .header("User-Agent", agent)
        .json(&json!({"file_id":id,"sub_format":"srt"}))
        .send()
        .await
        .map_err(|_| BAD)?;
    let reply: Value = serde_json::from_slice(&body(response).await?).map_err(|_| BAD)?;
    let link = Url::parse(reply["link"].as_str().ok_or(BAD)?).map_err(|_| BAD)?;
    if !trusted(&link) {
        return Err(BAD);
    }
    let response = http
        .get(link)
        .header("User-Agent", agent)
        .send()
        .await
        .map_err(|_| BAD)?;
    Ok(Some((srt::parse(&body(response).await?)?, matched)))
}
