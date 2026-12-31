//! Source documents are untrusted. Never forward credentials, scripts or HTML to a reader.
use super::{Chapter, Input, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use encoding_rs::{Encoding, GB18030, UTF_8};
use regex::Regex;
use reqwest::{Client, Url, redirect::Policy};
use scraper::{Html, Selector};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    sync::LazyLock,
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "../../../tests/app/novels/source/tests.rs"]
mod tests;

const BAD: &str = "未识别到章节，请检查书源网址和目录规则";
const CONTENT: &str = "未读到完整中文正文，请检查正文规则或书源权限";
const NETWORK: &str = "书源暂不可用，请检查站点、集成服务和允许的书源域名";
const LIMIT: usize = 20_000;
const MAX: usize = 16 << 20;
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^第[零〇一二三四五六七八九十百千万两0-9０-９]+([卷章节回話话部])(?:$|[\s:：、.·-]|[^，。．！？；]{1,24}$)").unwrap()
});
static BREAK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<(?:br\s*/?|/p|/div|/li)>").unwrap());

pub(super) fn address(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).or(Err(BAD))?;
    if url.as_str().len() > 1800
        || !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(BAD);
    }
    Ok(url)
}

pub(super) fn selector(rule: &str) -> Result<Selector> {
    if rule.len() > 250 || rule.matches(['(', '[', '>']).count() > 12 {
        return Err("选择器过长");
    }
    Selector::parse(rule).map_err(|_| "请检查 CSS 选择器")
}

fn plain(html: &str) -> String {
    let text = BREAK.replace_all(html, "\n");
    let fragment = Html::parse_fragment(&text);
    let mut result = String::new();
    for node in fragment.tree.nodes() {
        if let Some(t) = node.value().as_text()
            && !node.ancestors().any(|n| {
                n.value().as_element().is_some_and(|e| {
                    matches!(
                        e.name(),
                        "script"
                            | "style"
                            | "noscript"
                            | "nav"
                            | "aside"
                            | "footer"
                            | "head"
                            | "form"
                            | "button"
                    )
                })
            })
        {
            result.push_str(t);
        }
    }
    clean(&result)
}

fn clean(s: &str) -> String {
    s.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn valid(body: &str) -> bool {
    body.chars()
        .filter(|c| ('\u{3400}'..='\u{9fff}').contains(c))
        .take(5)
        .count()
        == 5
        && ![
            "请登录后阅读",
            "登录后查看",
            "需要付费",
            "订阅本章",
            "验证码验证",
            "本章防盗",
            "请购买本章",
        ]
        .iter()
        .any(|s| body.contains(s))
}

struct Entry {
    key: String,
    title: String,
    body: String,
    link: Option<Url>,
}
impl Entry {
    fn new(key: &str, title: &str, body: String, link: Option<Url>) -> Result<Self> {
        let title = title.trim();
        if title.is_empty() || title.len() > 512 || key.is_empty() {
            return Err(BAD);
        }
        Ok(Self {
            key: URL_SAFE_NO_PAD.encode(Sha256::digest(key.as_bytes())),
            title: title.into(),
            body,
            link,
        })
    }
}

fn link(base: &Url, path: &str) -> Result<Url> {
    let url = base.join(path.trim()).or(Err(BAD))?;
    if url.origin() != base.origin() || url == *base {
        return Err("章节链接与目录不在同一站点或指向自身");
    }
    address(url.as_str())
}

fn directory(base: &Url, source: &str, rule: &str) -> Result<Vec<Entry>> {
    let doc = Html::parse_document(source);
    let rule = if rule.is_empty() {
        "#list a, .chapter-list a, .chapters a, #chapters a, .book-list a, dl dd a"
    } else {
        rule
    };
    let links = selector(rule)?;
    doc.select(&links)
        .filter_map(|e| Some((e.attr("href")?, e.text().collect::<String>())))
        .take(LIMIT + 1)
        .map(|(path, title)| {
            let url = link(base, path)?;
            Entry::new(url.as_str(), &title, String::new(), Some(url.clone()))
        })
        .collect()
}

fn feed(base: &Url, source: &str) -> Result<Vec<Entry>> {
    let doc = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            nodes_limit: 150_000,
            ..Default::default()
        },
    )
    .or(Err(BAD))?;
    let mut entries = Vec::new();
    for item in doc
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "item" | "entry"))
        .take(LIMIT + 1)
    {
        let field = |name: &str| item.children().find(|n| n.tag_name().name() == name);
        let text = |name: &str| field(name).and_then(|n| n.text()).unwrap_or("").trim();
        let path = field("link")
            .and_then(|e| e.attribute("href"))
            .unwrap_or_else(|| text("link"));
        let title = text("title");
        let key = [text("guid"), text("id"), path, title]
            .into_iter()
            .find(|s| !s.is_empty())
            .ok_or(BAD)?;
        let mut body = plain(
            [text("encoded"), text("content")]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_default(),
        );
        let mut url = None;
        if body.is_empty() {
            if path.is_empty() {
                body = plain(text("description"));
            } else {
                url = Some(link(base, path)?);
            }
        }
        entries.push(Entry::new(key, title, body, url)?);
    }
    // The default publishing order for feeds is newest first.
    entries.reverse();
    Ok(entries)
}

fn book(source: &str) -> Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut volume = "";
    let mut prefix = String::new();
    for s in source.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if s.len() <= 300
            && let Some(parts) = HEADING.captures(s)
        {
            if matches!(&parts[1], "卷" | "部") {
                volume = s;
                continue;
            }
            if entries.len() >= LIMIT {
                return Err(BAD);
            }
            let title = format!("{volume} {s}");
            entries.push(Entry::new(&title, &title, String::new(), None)?);
        } else if let Some(last) = entries.last_mut() {
            last.body.push_str(s);
            last.body.push('\n');
        } else {
            prefix.push_str(s);
            prefix.push('\n');
        }
    }
    // A text may list its headings before the chapters, or repeat a heading
    // across a page break. Prefer the last occurrence over a contents stub.
    let mut seen = HashSet::new();
    entries.reverse();
    entries.retain(|entry| seen.insert(entry.key.clone()));
    entries.reverse();
    if let Some(first) = entries.first_mut() {
        first.body.insert_str(0, &prefix);
    }
    Ok(entries)
}

fn parse(input: &Input, url: &Url, raw: &str) -> Result<(Vec<Entry>, bool)> {
    let s = raw.trim_start();
    let end = s.contains("*** END OF THE PROJECT GUTENBERG EBOOK");
    let mut entries = if s.starts_with('<')
        && ["<rss", "<feed", "<rdf:RDF"]
            .iter()
            .any(|prefix| s.contains(prefix))
    {
        feed(url, s)?
    } else if s.starts_with('<') {
        directory(url, s, &input.links)?
    } else {
        book(s)?
    };
    let mut seen = HashSet::new();
    entries.retain(|entry| seen.insert(entry.key.clone()));
    if entries.is_empty() || entries.len() > LIMIT {
        return Err(BAD);
    }
    if input.reverse {
        entries.reverse();
    }
    Ok((entries, end))
}

async fn get(client: &Client, url: &Url) -> Result<String> {
    let (base, key) = mymedia_peers::integration("novel").or(Err(NETWORK))?;
    let mut endpoint = Url::parse(&base).or(Err(NETWORK))?;
    endpoint.set_query(Some(url.as_str()));
    let response = mymedia_peers::adapter::send(client.get(endpoint).bearer_auth(key))
        .await
        .or(Err(NETWORK))?;
    if !response.status().is_success() {
        return Err(NETWORK);
    }
    let bytes = response.bytes().await.or(Err(NETWORK))?;
    decode(&bytes)
}

fn decode(bytes: &[u8]) -> Result<String> {
    if bytes.len() > MAX {
        return Err("书源单次响应超过 16 MiB");
    }
    let (encoding, start) = Encoding::for_bom(bytes).unwrap_or((UTF_8, 0));
    let raw = encoding
        .decode_without_bom_handling_and_without_replacement(&bytes[start..])
        .or_else(|| GB18030.decode_without_bom_handling_and_without_replacement(bytes))
        .ok_or(BAD)?;
    if raw.contains('\0') {
        return Err(BAD);
    }
    Ok(raw.into_owned())
}

async fn chapter(client: &Client, url: &Url, rules: String) -> Result<String> {
    let html = get(client, url).await?;
    tokio::task::spawn_blocking(move || {
        let doc = Html::parse_document(&html);
        let rule = if rules.is_empty() {
            "#content, #chaptercontent, .chapter-content, .read-content, article"
        } else {
            &rules
        };
        let region = selector(rule)?;
        let el = doc.select(&region).next().ok_or(CONTENT)?;
        Ok::<_, &'static str>(plain(&el.inner_html()))
    })
    .await
    .or(Err(CONTENT))?
}

pub(super) struct Batch {
    pub order: Vec<String>,
    pub chapters: Vec<Chapter>,
    pub warning: Option<&'static str>,
    pub more: bool,
    pub offset: usize,
    pub finished: bool,
}

fn full(requests: usize, elapsed: Duration) -> bool {
    requests >= 12 || elapsed >= Duration::from_secs(50)
}

fn validate_batch(bytes: usize, count: usize) -> Result<()> {
    if bytes > MAX || count > LIMIT {
        return Err("章节数量或正文超出单本限制");
    }
    Ok(())
}

pub(super) async fn fetch(
    input: Input,
    known: HashSet<String>,
    retry_offset: usize,
) -> Result<Batch> {
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .or(Err(NETWORK))?;
    let url = address(&input.link)?;
    let raw = get(&client, &url).await?;
    let rule = input.body.clone();
    let (entries, finished) = tokio::task::spawn_blocking(move || parse(&input, &url, &raw))
        .await
        .or(Err(BAD))??;
    let mut batch = Batch {
        order: entries.iter().map(|e| e.key.clone()).collect(),
        chapters: vec![],
        warning: None,
        more: false,
        offset: 0,
        finished,
    };
    let mut requests = 0;
    let mut bytes = 0;
    // Advance past inaccessible pages so a long stretch of broken links cannot
    // starve later chapters. Return to the first gap after reaching the end.
    let missing: Vec<_> = entries
        .into_iter()
        .filter(|e| !known.contains(&e.key))
        .collect();
    let skip = if retry_offset < missing.len() {
        retry_offset
    } else {
        0
    };
    if skip > 0 {
        batch.warning = Some("部分章节未保存，将在本轮结束后重试");
    }
    let started = Instant::now();
    for (index, entry) in missing.into_iter().enumerate().skip(skip) {
        let mut body = entry.body;
        if let Some(url) = entry.link {
            if full(requests, started.elapsed()) {
                batch.offset = index - batch.chapters.len();
                batch.more = true;
                break;
            }
            requests += 1;
            match chapter(&client, &url, rule.clone()).await {
                Ok(text) => body = text,
                Err(reason) => {
                    batch.warning = Some(reason);
                    continue;
                }
            }
        }
        if !valid(&body) {
            batch.warning = Some(CONTENT);
            continue;
        }
        bytes += body.len();
        validate_batch(bytes, known.len() + batch.chapters.len() + 1)?;
        batch.chapters.push(Chapter {
            id: entry.key,
            title: entry.title,
            body,
        });
    }
    Ok(batch)
}
