use super::setting;
use crate::media::language;
use reqwest::{Client, Response, StatusCode, Url, redirect::Policy};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{fs, io::AsyncReadExt};

pub(super) const BUSY: &str = "翻译服务暂不可用，请检查服务健康状态和模型限流后重试";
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
pub(super) struct Search {
    mirror: Option<(Client, Url)>,
    remaining: Duration,
}

impl Search {
    pub(super) fn new(remote: bool) -> Self {
        let mirror = remote
            .then(|| setting("MYMEDIA_SUBTITLE_MIRROR"))
            .flatten()
            .and_then(|base| Url::parse(&base).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
            .and_then(|url| Some((client().ok()?, url)));
        Self {
            mirror,
            remaining: Duration::from_secs(20),
        }
    }

    pub(super) async fn find(&mut self, video: &Path, language: &str) -> Work<Option<Vec<Cue>>> {
        let name = format!(
            "{}.{language}.srt",
            video
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("文件名无效")?
        );
        if let Some(dir) = setting("MYMEDIA_SUBTITLE_INBOX") {
            let path = Path::new(&dir).join(&name);
            match fs::symlink_metadata(&path).await {
                Ok(_) => return Ok(Some(srt::parse(&local(&path).await?)?)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && Path::new(&dir).is_dir() => {}
                _ => return Err("字幕收件目录不可访问"),
            }
        }
        // Reuse the connection and bound all alias lookups together. The local
        // inbox remains available for every alias even if the mirror is offline.
        let Some((client, base)) = &self.mirror else {
            return Ok(None);
        };
        if self.remaining.is_zero() {
            return Ok(None);
        }
        let bad = "字幕镜像不可用";
        let mut url = base.clone();
        url.path_segments_mut()
            .map_err(|_| bad)?
            .pop_if_empty()
            .push(&name);
        let start = Instant::now();
        let response = client
            .get(url)
            .timeout(self.remaining.min(Duration::from_secs(12)))
            .send()
            .await;
        let result = match response {
            Ok(response) if response.status() == StatusCode::NOT_FOUND => Ok(None),
            Ok(response) if matches!(response.status().as_u16(), 401 | 403 | 429) => {
                self.mirror = None;
                Err(bad)
            }
            Ok(response) => body(response)
                .await
                .and_then(|raw| srt::parse(&raw))
                .map(Some),
            Err(_) => {
                self.mirror = None;
                Err(bad)
            }
        };
        self.remaining = self.remaining.saturating_sub(start.elapsed());
        result
    }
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
