//! Public SPlayer lookup. Only send the four content digests, a fixed dummy
//! filename and a language. Candidate tickets and media paths stay private.
use super::{
    Task, process,
    providers::{self, UNAVAILABLE},
    rate::Limit,
};
use crate::{
    db,
    media::{self, language, subtitle_text},
};
use encoding_rs::{Encoding, GB18030, UTF_8};
use md5::{Digest, Md5};
use regex::Regex;
use reqwest::{Client, RequestBuilder, Response, StatusCode, Url};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::VecDeque,
    io::SeekFrom,
    path::Path,
    sync::LazyLock,
    time::{Duration, Instant},
};
use subtitle_core::{self as srt, Cue, Work, timing::within};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    time::timeout,
};

#[cfg(test)]
mod tests;

const API: &str = "https://www.shooter.cn/api/subapi.php";
const BAD: &str = "射手字幕格式、语言或时间轴无效";
const BLOCK: u64 = 4096;
const MAX_REPLY: usize = 64 * 1024;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const REQUEST: Duration = Duration::from_secs(10);
static LIMIT: Limit = Limit::new(Duration::from_secs(1));

pub(super) struct Candidate {
    pub(super) label: &'static str,
    pub(super) matched: bool,
}

struct Ticket {
    url: Url,
    delay: i32,
    styled: bool,
}

pub(super) struct Search {
    http: Client,
    hash: String,
    version: String,
    target: &'static str,
    languages: VecDeque<&'static str>,
    label: &'static str,
    tickets: VecDeque<Ticket>,
    remaining: Duration,
    downloads: usize,
}

fn available(t: &Task) -> bool {
    !t.review && !t.private_media() && t.valid() && (!t.auto_fill || t.auto_enabled())
}

// SPlayer's original sphash.cc divides before doubling the second offset.
// This is a media lookup protocol, never an integrity or authorization check.
async fn fingerprint(path: &Path, version: &str) -> Work<Option<String>> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .map_err(|_| UNAVAILABLE)?;
    let meta = file.metadata().await.map_err(|_| UNAVAILABLE)?;
    let size = meta.len();
    if !meta.is_file() || size < BLOCK * 2 || media::version(&meta) != version {
        return Ok(None);
    }
    let mut block = vec![0; BLOCK as usize];
    let mut parts = Vec::with_capacity(4);
    for pos in [BLOCK, size / 3 * 2, size / 3, size - BLOCK * 2] {
        file.seek(SeekFrom::Start(pos))
            .await
            .map_err(|_| UNAVAILABLE)?;
        // The second read may reach EOF for a short clip (8–12 KiB).
        let bytes = &mut block[..BLOCK.min(size - pos) as usize];
        file.read_exact(bytes).await.map_err(|_| UNAVAILABLE)?;
        let digest = u128::from_be_bytes(Md5::digest(bytes).into());
        parts.push(format!("{digest:032x}"));
    }
    let after = file.metadata().await.map_err(|_| UNAVAILABLE)?;
    Ok((media::version(&after) == version).then(|| parts.join(";")))
}

fn languages(locale: &str, allow_foreign: bool) -> VecDeque<&'static str> {
    let mut result = VecDeque::new();
    let target = language::tag(locale);
    if target.is_empty() {
        return result;
    }
    for label in ["en", "zh"] {
        if language::matches(label, target) {
            result.push_front(label);
        } else if allow_foreign {
            result.push_back(label);
        }
    }
    result
}

// The nonce contains 16 arbitrary bytes. Never round-trip it through UTF-8,
// accept redirects or pass through unrelated query parameters.
fn ticket_url(link: &str) -> Option<Url> {
    static TICKET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A\?fetch=[A-Za-z0-9_-]{32,1024}(?:=|%3[Dd]){0,2}&nonce=(?:[A-Za-z0-9._~+-]|%[A-Fa-f0-9]{2}){16}\z").unwrap()
    });
    let suffix = link.strip_prefix(API)?;
    if link.len() > 2048 || !TICKET.is_match(suffix) {
        return None;
    }
    Url::parse(link).ok()
}

fn tickets(bytes: &[u8]) -> Work<VecDeque<Ticket>> {
    if bytes == [0xff] {
        return Ok(VecDeque::new());
    }
    let reply: Value = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    let mut choices = VecDeque::new();
    for row in reply.as_array().ok_or(BAD)?.iter().take(16) {
        let Some([file]) = row["Files"].as_array().map(Vec::as_slice) else {
            continue;
        };
        let Some(delay) = row["Delay"].as_i64().and_then(|d| i32::try_from(d).ok()) else {
            continue;
        };
        let styled = match file["Ext"].as_str().map(str::to_ascii_lowercase).as_deref() {
            Some("srt") => false,
            Some("ass" | "ssa") => true,
            _ => continue,
        };
        let Some(url) = file["Link"].as_str().and_then(ticket_url) else {
            continue;
        };
        if !choices.iter().any(|entry: &Ticket| entry.url == url) {
            choices.push_back(Ticket { url, delay, styled });
        }
    }
    choices.make_contiguous().sort_by_key(|entry| entry.styled);
    choices.truncate(3);
    Ok(choices)
}

fn checked(response: Response) -> Work<Response> {
    LIMIT.check(&response)?;
    match response.status() {
        StatusCode::OK => Ok(response),
        status if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT => {
            Err(UNAVAILABLE)
        }
        _ => Err(BAD),
    }
}

fn lookup(http: &Client, hash: &str, label: &str) -> RequestBuilder {
    let fields = [
        ("filehash", hash),
        ("pathinfo", "video.mkv"),
        ("format", "json"),
        ("lang", if label == "zh" { "chn" } else { "eng" }),
    ];
    http.post(API).form(&fields).timeout(REQUEST)
}

async fn reply(response: Response) -> Work<VecDeque<Ticket>> {
    let mut response = checked(response)?;
    if response
        .content_length()
        .is_some_and(|n| n > MAX_REPLY as u64)
    {
        return Err(BAD);
    }
    let mut reply = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
        if chunk.len() > MAX_REPLY - reply.len() {
            return Err(BAD);
        }
        reply.extend_from_slice(&chunk);
    }
    tickets(&reply)
}

fn decode(bytes: &[u8]) -> Work<Cow<'_, str>> {
    let text = if let Some((encoding, skip)) = Encoding::for_bom(bytes) {
        encoding.decode_without_bom_handling_and_without_replacement(&bytes[skip..])
    } else {
        UTF_8
            .decode_without_bom_handling_and_without_replacement(bytes)
            .or_else(|| GB18030.decode_without_bom_handling_and_without_replacement(bytes))
    };
    text.filter(|text| text.len() <= MAX_BYTES && !text.contains('\0'))
        .ok_or(BAD)
}

// Older releases use CR line endings and blank lines inside bilingual cues.
// Normalize only the separators. Preserve every line of text and all times
// for the same strict parser used by local subtitles.
fn plain(text: &str) -> Work<Vec<Cue>> {
    let mut normalized = String::with_capacity(text.len());
    let mut lines = text
        .split(['\r', '\n'])
        .filter(|line| !line.trim().is_empty())
        .peekable();
    while let Some(line) = lines.next() {
        if line.trim().parse::<u32>().is_ok()
            && lines.peek().is_some_and(|next| next.contains("-->"))
        {
            normalized.push('\n');
        }
        normalized.push_str(line);
        normalized.push('\n');
    }
    srt::parse(normalized.as_bytes())
}

fn dialogue(cues: &[Cue], label: &str) -> bool {
    if !subtitle_text::matches(cues, label, false) {
        return false;
    }
    // A Chinese opening credit on an English track is not a translation.
    label != "zh"
        || cues.chunks(cues.len().div_ceil(3)).all(|section| {
            let count = section
                .iter()
                .filter(|cue| cue.text.chars().any(|c| ('㐀'..='鿿').contains(&c)))
                .count();
            count * 3 >= section.len()
        })
}

async fn parse(
    bytes: &[u8],
    styled: bool,
    delay: i32,
    duration: f64,
    label: &str,
) -> Work<Vec<Cue>> {
    let text = decode(bytes)?;
    let mut cues = if styled {
        // Force the ASS demuxer on a local temporary file. Never pass the
        // remote URL or a provider-supplied filename to FFmpeg.
        let tmp = tempfile::Builder::new()
            .suffix(".ass")
            .tempfile_in(db::data())
            .map_err(|_| UNAVAILABLE)?;
        let (file, path) = tmp.into_parts();
        let mut file = fs::File::from_std(file);
        file.write_all(text.as_bytes())
            .await
            .map_err(|_| UNAVAILABLE)?;
        file.flush().await.map_err(|_| UNAVAILABLE)?;
        process::existing(&path, 0).await?
    } else {
        plain(&text)?
    };
    let offset = i64::from(delay);
    if !within(&cues, duration, offset) || !dialogue(&cues, label) {
        return Err(BAD);
    }
    for cue in &mut cues {
        cue.start += offset;
        cue.end += offset;
    }
    Ok(cues)
}

impl Search {
    pub(super) async fn new(t: &Task, allow_foreign: bool) -> Work<Option<Self>> {
        let languages = languages(&t.language, allow_foreign);
        if languages.is_empty() || !available(t) {
            return Ok(None);
        }
        let Some((version, _)) = t.version.rsplit_once(':') else {
            return Ok(None);
        };
        let Some(hash) = timeout(REQUEST, fingerprint(Path::new(&t.path), version))
            .await
            .map_err(|_| UNAVAILABLE)??
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            http: providers::client()?,
            hash,
            version: t.version.clone(),
            target: language::tag(&t.language),
            languages,
            label: "",
            tickets: VecDeque::new(),
            remaining: Duration::from_secs(30),
            downloads: 4,
        }))
    }

    fn current(&self, t: &Task) -> bool {
        self.version == t.version && self.target == language::tag(&t.language) && available(t)
    }

    async fn fetch(&mut self, t: &Task) -> Work<Option<(Candidate, Vec<Cue>)>> {
        while self.tickets.is_empty() {
            let Some(label) = self.languages.pop_front() else {
                return Ok(None);
            };
            LIMIT.permit().await?;
            if !self.current(t) {
                return Ok(None);
            }
            self.label = label;
            let response = lookup(&self.http, &self.hash, label)
                .send()
                .await
                .map_err(|_| UNAVAILABLE)?;
            self.tickets = reply(response).await?;
        }
        LIMIT.permit().await?;
        if !self.current(t) {
            return Ok(None);
        }
        let Some(ticket) = self.tickets.pop_front() else {
            return Ok(None);
        };
        self.downloads -= 1;
        let response = self
            .http
            .get(ticket.url)
            .timeout(REQUEST)
            .send()
            .await
            .map_err(|_| UNAVAILABLE)?;
        let bytes = providers::body(checked(response)?).await?;
        let cues = parse(&bytes, ticket.styled, ticket.delay, t.duration, self.label).await?;
        if !self.current(t) {
            return Ok(None);
        }
        Ok(Some((
            Candidate {
                label: self.label,
                matched: language::matches(self.label, self.target),
            },
            cues,
        )))
    }

    pub(super) async fn next(&mut self, t: &Task) -> Option<Work<(Candidate, Vec<Cue>)>> {
        if self.remaining.is_zero() || self.downloads == 0 {
            return None;
        }
        let start = Instant::now();
        let result = timeout(self.remaining, self.fetch(t))
            .await
            .unwrap_or(Err(UNAVAILABLE));
        self.remaining = if matches!(result, Ok(None) | Err(UNAVAILABLE)) {
            Duration::ZERO
        } else {
            self.remaining.saturating_sub(start.elapsed())
        };
        result.transpose()
    }
}
