use super::setting;
use crate::media::language;
use reqwest::{Client, Response, StatusCode, Url, redirect::Policy};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{fs, io::AsyncReadExt};

pub(super) const BUSY: &str = "翻译服务暂不可用，请检查服务健康状态和模型限流后重试";
pub(super) const UNAVAILABLE: &str = "暂未找到可用字幕，请检查下载源或配置本地 Whisper 转写";
pub(super) const TRANSCRIPTION_FAILED: &str = "本地转写未完成，请检查音轨、whisper-cli 和模型";
pub(super) const REJECTED: &str = "字幕格式、语言或时间轴未通过验收，已保留原件，暂无合格替代字幕";
const MAX: usize = 4 * 1024 * 1024;

pub(super) async fn local(path: &Path) -> Work<Vec<u8>> {
    let bad = "无法读取字幕文件或路径异常";
    if fs::canonicalize(path).await.map_err(|_| bad)? != path {
        return Err(bad);
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
        .map_err(|_| bad)?;
    if !file.metadata().await.map_err(|_| bad)?.is_file() {
        return Err(bad);
    }
    let mut bytes = Vec::new();
    file.take(MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| bad)?;
    if bytes.len() > MAX {
        return Err("字幕过大");
    }
    Ok(bytes)
}

pub(super) fn client() -> Work<Client> {
    Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(45))
        .no_proxy()
        .build()
        .map_err(|_| "无法初始化服务连接")
}

pub(super) async fn body(mut response: Response) -> Work<Vec<u8>> {
    if !response.status().is_success() {
        return Err("字幕或翻译服务请求失败，请核对地址、授权和额度");
    }
    if response
        .content_length()
        .is_some_and(|size| size > MAX as u64)
    {
        return Err("服务返回内容过大");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "服务返回不完整")? {
        if bytes.len() + chunk.len() > MAX {
            return Err("服务返回内容过大");
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

// Only request the exact media basename from a configured static SRT mirror.
// Do not expose a media path or let a browser request choose a server URL.
pub(super) enum Source {
    Inbox(Option<PathBuf>),
    Mirror {
        client: Client,
        base: Url,
        remaining: Duration,
    },
}

pub(super) fn named_sources(remote: bool) -> Vec<Source> {
    let inbox = setting("MYMEDIA_SUBTITLE_INBOX").map(PathBuf::from);
    let (primary, others) = if remote {
        (
            setting("MYMEDIA_SUBTITLE_MIRROR"),
            setting("MYMEDIA_SUBTITLE_FALLBACK_MIRRORS"),
        )
    } else {
        (None, None)
    };
    sources(
        inbox,
        primary.as_deref(),
        others.as_deref(),
        Duration::from_secs(20),
    )
}

pub(super) fn sources(
    inbox: Option<PathBuf>,
    primary: Option<&str>,
    others: Option<&str>,
    budget: Duration,
) -> Vec<Source> {
    let mut sources = Vec::with_capacity(4);
    if let Some(root) = inbox {
        sources.push(Source::Inbox(Some(root)));
    }
    let mut mirrors = Vec::new();
    for base in primary
        .into_iter()
        .chain(others.unwrap_or_default().split_whitespace())
    {
        let Ok(mut url) = Url::parse(base) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            continue;
        }
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty();
        }
        if !mirrors.contains(&url) {
            mirrors.push(url);
            if mirrors.len() == 3 {
                break;
            }
        }
    }
    // Reserve a share for each station. A hung primary cannot spend the entire budget.
    if !mirrors.is_empty()
        && let Ok(client) = client()
    {
        let remaining = budget / mirrors.len() as u32;
        sources.extend(mirrors.into_iter().map(|base| Source::Mirror {
            client: client.clone(),
            base,
            remaining,
        }));
    }
    sources
}

impl Source {
    pub(super) fn available(&self) -> bool {
        match self {
            Self::Inbox(dir) => dir.is_some(),
            Self::Mirror { remaining, .. } => !remaining.is_zero(),
        }
    }

    pub(super) fn remote(&self) -> bool {
        matches!(self, Self::Mirror { .. })
    }

    pub(super) async fn read(&mut self, video: &Path, label: &str) -> Work<Option<Vec<Cue>>> {
        let (client, base, remaining) = match self {
            Self::Inbox(dir) => {
                let Some(root) = dir else { return Ok(None) };
                let path = root.join(name(video, label)?);
                return match fs::symlink_metadata(&path).await {
                    Ok(_) => Ok(Some(srt::parse(&local(&path).await?)?)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    _ => {
                        *dir = None;
                        Err(UNAVAILABLE)
                    }
                };
            }
            Self::Mirror {
                client,
                base,
                remaining,
            } => (client, base, remaining),
        };
        if remaining.is_zero() {
            return Ok(None);
        }
        let bad = "字幕镜像不可用";
        let mut url = base.clone();
        url.path_segments_mut()
            .map_err(|_| bad)?
            .pop_if_empty()
            .push(&name(video, label)?);
        let start = Instant::now();
        let response = client
            .get(url)
            .timeout((*remaining).min(Duration::from_secs(12)))
            .send()
            .await;
        let result = match response {
            Ok(response) if response.status() == StatusCode::NOT_FOUND => Ok(None),
            Ok(response) if matches!(response.status().as_u16(), 401 | 403 | 429) => {
                *remaining = Duration::ZERO;
                Err(UNAVAILABLE)
            }
            // A mirror can proxy multiple upstreams. A failed language route
            // must not suppress another language within the remaining budget.
            Ok(response)
                if response.status().is_server_error()
                    || response.status() == StatusCode::REQUEST_TIMEOUT =>
            {
                Err(UNAVAILABLE)
            }
            Ok(response) => body(response)
                .await
                .and_then(|raw| srt::parse(&raw))
                .map(Some),
            Err(_) => {
                *remaining = Duration::ZERO;
                Err(UNAVAILABLE)
            }
        };
        *remaining = remaining.saturating_sub(start.elapsed());
        result
    }
}

fn name(video: &Path, label: &str) -> Work<String> {
    if label.is_empty()
        || !label
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
    {
        return Err("字幕语言无效");
    }
    let name = video
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("文件名无效")?;
    Ok(format!("{name}.{label}.srt"))
}

// Preserve the legacy zh target accepted by existing bridges. Other locales
// keep regional spelling when known, with no arbitrary library text in a prompt.
pub(super) fn target_language(locale: &str) -> &str {
    match language::tag(locale) {
        "zh" => "zh",
        "zh-Hant" if locale.eq_ignore_ascii_case("zh-HK") => "zh-HK",
        "zh-Hant" => "zh-TW",
        tag if locale.split_once('-').is_some_and(|(base, region)| {
            base.eq_ignore_ascii_case(tag)
                && region.len() == 2
                && region.bytes().all(|c| c.is_ascii_alphabetic())
        }) =>
        {
            locale
        }
        tag => tag,
    }
}
