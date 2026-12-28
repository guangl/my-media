//! Optional exact-number lookup for tagged private libraries. The switch is
//! independent of local caption processing. Do not send paths or actor names.
use super::{Task, providers, setting};
use crate::{
    media::{language, subtitle_text},
    metadata::harvest,
};
use percent_encoding::percent_decode_str;
use regex::Regex;
use reqwest::{Client, Url};
use scraper::{Html, Selector};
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

fn links(bytes: &[u8], page: &Url, lang: &str) -> Work<(Url, Option<Url>)> {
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
    Ok((
        pick("ja").ok_or(INVALID)?,
        if lang == "ja" { None } else { pick(lang) },
    ))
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
