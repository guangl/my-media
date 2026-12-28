//! Optional exact-number lookup for tagged private libraries. The switch is
//! independent of local caption processing. Do not send paths or actor names.
use super::{Task, providers, setting};
use crate::subscriptions::prepare::cache;
use crate::{
    media::{language, subtitle_text},
    metadata::harvest,
};
use percent_encoding::percent_decode_str;
use regex::Regex;
use reqwest::{Client, Url};
use scraper::{Html, Selector};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::VecDeque,
    path::Path,
    sync::LazyLock,
    time::{Duration, Instant},
};
use subtitle_core::{
    self as srt, Cue, Work,
    timing::{speech::SECONDS, within},
};

#[cfg(test)]
mod tests;

const ORIGIN: &str = "https://www.subtitlecat.com";
const MAX_EDITIONS: usize = 3;
const INVALID: &str = "字幕版本或语言无法核实";
const UNAVAILABLE: &str = providers::UNAVAILABLE;

pub(super) struct Edition {
    japanese: Url,
    target: Option<Url>,
}

impl Edition {
    pub(super) fn has_target(&self) -> bool {
        self.target.is_some()
    }
}

pub(super) struct Search {
    client: Client,
    budget: Duration,
    pages: VecDeque<Url>,
    language: &'static str,
}

fn identifier(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let code = harvest::private_flat_number(stem)?;
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Z]{2,8}-[0-9]{3,6}$").unwrap());
    NUMBER.is_match(&code).then_some(code)
}

pub(super) fn opt_in(t: &Task) -> bool {
    t.private
        && t.auto_fill
        && t.duration >= 3. * f64::from(SECONDS)
        && t.auto_enabled()
        && setting("MYMEDIA_PRIVATE_SUBTITLECAT").as_deref() == Some("1")
        && Path::new(&t.path).parent() == Some(Path::new(&t.root))
        && t.valid()
}

fn source_url(href: &str) -> Option<Url> {
    let path = match href.strip_prefix(ORIGIN) {
        Some(path) => path.strip_prefix('/')?,
        None => href.strip_prefix('/').unwrap_or(href),
    };
    let (folder, name) = path.strip_prefix("subs/")?.split_once('/')?;
    if !(1..=10).contains(&folder.len())
        || !folder.bytes().all(|b| b.is_ascii_digit())
        || !(1..=250).contains(&name.len())
    {
        return None;
    }
    // Search results use escaped names, download buttons often use literal
    // punctuation. Compare a single decoded segment, never interpret a path.
    let plain = percent_decode_str(name).decode_utf8().ok()?;
    if matches!(plain.as_ref(), "." | "..")
        || plain.trim() != plain
        || plain.contains(['/', '?', '#', '\\', '%'])
        || plain.chars().any(char::is_control)
    {
        return None;
    }
    Url::parse(&format!("{ORIGIN}/{path}")).ok()
}

fn filename(url: &Url) -> Option<Cow<'_, str>> {
    percent_decode_str(url.path_segments()?.next_back()?)
        .decode_utf8()
        .ok()
}

fn matches(name: &str, code: &str) -> bool {
    static CODE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i-u)[a-z]{2,10}-[0-9]{3,7}").unwrap());
    let mut ids = CODE.find_iter(name);
    ids.next().is_some_and(|id| {
        id.as_str().eq_ignore_ascii_case(code)
            && !name[..id.start()].ends_with(|c: char| c.is_ascii_alphanumeric())
            && !name[id.end()..].starts_with(|c: char| c.is_ascii_alphanumeric())
    }) && ids.next().is_none()
        && harvest::private_number_matches(name, code)
}

fn pages(bytes: &[u8], code: &str) -> Work<VecDeque<Url>> {
    let doc = Html::parse_document(std::str::from_utf8(bytes).map_err(|_| INVALID)?);
    let links = Selector::parse("table.sub-table tr td a[href]").unwrap();
    let mut out = VecDeque::new();
    for a in doc.select(&links) {
        let Some(url) = a.attr("href").and_then(source_url) else {
            continue;
        };
        if filename(&url).is_some_and(|file| {
            file.strip_suffix(".html")
                .is_some_and(|name| matches(name, code))
        }) && matches(&a.text().collect::<String>(), code)
            && !out.contains(&url)
        {
            out.push_back(url);
            if out.len() >= MAX_EDITIONS {
                break;
            }
        }
    }
    Ok(out)
}

fn candidates(bytes: &[u8], page: &Url, lang: &str) -> Work<(Option<Url>, Option<Url>)> {
    let doc = Html::parse_document(std::str::from_utf8(bytes).map_err(|_| INVALID)?);
    let anchors = Selector::parse("a[id][href]").unwrap();
    let pick = |label: &str| {
        let id = format!("download_{label}");
        let file = format!("{}-{label}.srt", filename(page)?.strip_suffix(".html")?);
        let mut urls = doc
            .select(&anchors)
            .filter(|a| a.attr("id") == Some(&id[..]));
        let url = source_url(urls.next()?.attr("href")?)?;
        (urls.next().is_none() && filename(&url)? == file).then_some(url)
    };
    Ok((pick("ja"), if lang == "ja" { None } else { pick(lang) }))
}

fn links(bytes: &[u8], page: &Url, lang: &str) -> Work<(Url, Option<Url>)> {
    let (original, target) = candidates(bytes, page, lang)?;
    Ok((original.ok_or(INVALID)?, target))
}

fn paired(source: &[Cue], target: &[Cue]) -> bool {
    source.len() == target.len()
        && source
            .iter()
            .zip(target)
            .all(|(a, b)| a.start == b.start && a.end == b.end)
}

// A few credits or names in the right script must not qualify a whole
// foreign track. Sample every third, including the middle and the ending.
fn plausible(cues: &[Cue], locale: &str) -> bool {
    if cues.len() < 7 {
        return false;
    }
    (0..3).all(|i| {
        let part = &cues[i * cues.len() / 3..(i + 1) * cues.len() / 3];
        if !subtitle_text::matches(part, locale, false) {
            return false;
        }
        let range = match language::tag(locale) {
            "zh" | "zh-Hant" => '㐀'..='鿿',
            "ja" => 'ぁ'..='ヿ',
            _ => return true,
        };
        part.iter()
            .filter(|cue| cue.text.chars().any(|ch| range.contains(&ch)))
            .count()
            * 2
            >= part.len()
    })
}

fn translation(source: &[Cue], target: &[Cue], locale: &str) -> bool {
    paired(source, target)
        && source
            .iter()
            .zip(target)
            .filter(|(a, b)| a.text.trim() != b.text.trim())
            .count()
            * 2
            > source.len()
        && plausible(target, locale)
}

impl Search {
    pub(super) async fn new(t: &Task) -> Work<Option<Self>> {
        if !opt_in(t) {
            return Ok(None);
        }
        let Some(code) = identifier(Path::new(&t.path)) else {
            return Ok(None);
        };
        let label = match language::tag(&t.language) {
            "zh" => "zh-CN",
            "zh-Hant" => "zh-TW",
            "" => return Ok(None),
            tag => tag,
        };
        let mut url = Url::parse(ORIGIN).unwrap();
        url.set_path("/index.php");
        url.query_pairs_mut().append_pair("search", &code);
        let mut search = Self {
            client: providers::client()?,
            budget: Duration::from_secs(35),
            pages: VecDeque::new(),
            language: label,
        };
        let html = search.read(t, url).await?;
        search.pages = pages(&html, &code)?;
        Ok(Some(search))
    }

    async fn read(&mut self, t: &Task, url: Url) -> Work<Vec<u8>> {
        if self.budget.is_zero() || !opt_in(t) {
            self.pages.clear();
            return Err(UNAVAILABLE);
        }
        let started = Instant::now();
        let response = self
            .client
            .get(url)
            .timeout(self.budget.min(Duration::from_secs(10)))
            .send()
            .await;
        let data = match response {
            Ok(r) if matches!(r.status().as_u16(), 401 | 403 | 429) => {
                self.pages.clear();
                Err(UNAVAILABLE)
            }
            Ok(r) => providers::body(r).await,
            Err(_) => Err(UNAVAILABLE),
        };
        self.budget = self.budget.saturating_sub(started.elapsed());
        data
    }

    pub(super) fn has_next(&self) -> bool {
        !self.pages.is_empty()
    }

    pub(super) async fn next(&mut self, t: &Task) -> Work<Edition> {
        let page = self.pages.pop_front().ok_or(UNAVAILABLE)?;
        let raw = self.read(t, page.clone()).await?;
        let (japanese, target) = links(&raw, &page, self.language)?;
        Ok(Edition { japanese, target })
    }

    pub(super) async fn original(&mut self, t: &Task, edition: &Edition) -> Work<Vec<Cue>> {
        let japanese = srt::parse(&self.read(t, edition.japanese.clone()).await?)?;
        if !within(&japanese, t.duration, 0) || !plausible(&japanese, "ja") {
            return Err(INVALID);
        }
        Ok(japanese)
    }

    pub(super) async fn localized(
        &mut self,
        t: &Task,
        edition: Edition,
        source: &[Cue],
    ) -> Option<Vec<Cue>> {
        // A broken translation does not invalidate its Japanese source.
        let raw = self.read(t, edition.target?).await.ok()?;
        let target = srt::parse(&raw).ok()?;
        translation(source, &target, &t.language).then_some(target)
    }
}

fn key(code: &str, locale: &str) -> String {
    format!("subtitlecat:{code}:{locale}")
}
async fn download(client: &Client, url: Url) -> Work<Vec<u8>> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|_| UNAVAILABLE)?;
    providers::body(response).await
}
async fn track(client: &Client, url: Option<Url>, language: &str) -> Option<Vec<Cue>> {
    let cues = srt::parse(&download(client, url?).await.ok()?).ok()?;
    plausible(&cues, language).then_some(cues)
}

pub(super) async fn prepare(w: &crate::subscriptions::prepare::Work) -> Work<&'static str> {
    let code = &w.id;
    let locale = &w.language;
    if setting("MYMEDIA_PRIVATE_SUBTITLECAT").as_deref() != Some("1")
        || !crate::library::private_auto_captions(&w.root)
        || identifier(Path::new(&format!("{code}.mp4"))).as_ref() != Some(code)
    {
        return Ok("未启用按番号查询或番号不受支持");
    }
    let label = match language::tag(locale) {
        "zh" => "zh-CN",
        "zh-Hant" => "zh-TW",
        "" => return Err(INVALID),
        tag => tag,
    };
    let client = providers::client()?;
    let mut url = Url::parse(ORIGIN).unwrap();
    url.set_path("/index.php");
    url.query_pairs_mut().append_pair("search", code);
    let urls = pages(&download(&client, url).await?, code)?;
    if urls.is_empty() {
        return Ok("未找到同番号字幕，入库后复查");
    }
    let mut pack = vec![];
    let mut fallback = None;
    for page in urls {
        let Ok(html) = download(&client, page.clone()).await else {
            continue;
        };
        let Ok((ja, other)) = candidates(&html, &page, label) else {
            continue;
        };
        let (source, target) =
            tokio::join!(track(&client, ja, "ja"), track(&client, other, locale));
        let target = if label == "ja" {
            source.clone()
        } else {
            target
        };
        if let Some(cues) = target
            && source
                .as_ref()
                .is_none_or(|org| label == "ja" || translation(org, &cues, locale))
        {
            let raw = srt::render_text(&cues, 21600., 0)?;
            let original = source
                .as_ref()
                .and_then(|s| srt::render_text(s, 21600., 0).ok());
            pack.push(json!({"ja":original,"target":raw}));
        } else if fallback.is_none() {
            fallback = source;
        }
    }
    if pack.is_empty()
        && let Some(source) = fallback
    {
        let raw = srt::render_text(&source, 21600., 0)?;
        cache::store(&format!("original:{}", key(code, locale)), raw.as_bytes())
            .await
            .map_err(|_| INVALID)?;
        let mut target = source.clone();
        if super::process::translation::early(&w.root, locale, &mut target)
            .await
            .is_err()
            || !translation(&source, &target, locale)
        {
            return Ok("已缓存原文，翻译待重试");
        }
        pack.push(json!({"ja":raw,"target":srt::render_text(&target,21600.,0)?}));
    }
    if pack.is_empty() {
        return Err(INVALID);
    }
    let bytes = serde_json::to_vec(&pack).map_err(|_| INVALID)?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(INVALID);
    }
    cache::store(&key(code, locale), &bytes)
        .await
        .map_err(|_| "字幕缓存写入失败")?;
    Ok("已缓存，待校时")
}

pub(super) async fn cached(t: &Task) -> Option<Vec<(Option<Vec<Cue>>, Vec<Cue>)>> {
    if !opt_in(t) {
        return None;
    }
    let code = identifier(Path::new(&t.path))?;
    let raw = cache::read(&key(&code, &t.language), 16 * 1024 * 1024).await?;
    let pack: Vec<Value> = serde_json::from_slice(&raw).ok()?;
    Some(
        pack.iter()
            .take(MAX_EDITIONS)
            .filter_map(|item| {
                let cues = srt::parse(item["target"].as_str()?.as_bytes()).ok()?;
                if !plausible(&cues, &t.language) || !within(&cues, t.duration, 0) {
                    return None;
                }
                let original = if item["ja"].is_null() {
                    None
                } else {
                    let ja = srt::parse(item["ja"].as_str()?.as_bytes()).ok()?;
                    if !plausible(&ja, "ja")
                        || (language::tag(&t.language) != "ja"
                            && !translation(&ja, &cues, &t.language))
                    {
                        return None;
                    }
                    Some(ja)
                };
                Some((original, cues))
            })
            .collect(),
    )
}
