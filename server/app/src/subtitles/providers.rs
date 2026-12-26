use super::setting;
use reqwest::{Client, Response, StatusCode, Url, redirect::Policy};
use serde::Deserialize;
use serde_json::json;
use std::{path::Path, time::Duration};
use subtitle_core::{self as srt, Cue, Work};
use tokio::{fs, io::AsyncReadExt};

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
pub(super) async fn search(video: &Path, language: &str) -> Work<Option<Vec<Cue>>> {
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
    let Some(base) = setting("MYMEDIA_SUBTITLE_MIRROR") else {
        return Ok(None);
    };
    let bad = "字幕镜像不可用";
    let mut url = Url::parse(&base).map_err(|_| bad)?;
    url.path_segments_mut()
        .map_err(|_| bad)?
        .pop_if_empty()
        .push(&name);
    let response = client()?.get(url).send().await.map_err(|_| bad)?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(Some(srt::parse(&body(response).await?)?))
}

#[derive(Deserialize)]
struct Batch {
    translations: Vec<String>,
}

// Only submit cue text. Timing and media stay local.
pub(super) async fn translate(cues: &mut [Cue]) -> Work<()> {
    let unset = "请配置翻译服务地址和令牌";
    let base = setting("MYMEDIA_TRANSLATION_URL").ok_or(unset)?;
    let token = setting("MYMEDIA_TRANSLATION_TOKEN").ok_or(unset)?;
    let client = client()?;
    let mut previous: Vec<(String, String)> = Vec::new();
    for start in (0..cues.len()).step_by(12) {
        let (_, remaining) = cues.split_at_mut(start);
        let (batch, following) = remaining.split_at_mut(remaining.len().min(12));
        let next: Vec<_> = following.iter().take(2).map(|c| c.text.as_str()).collect();
        let texts: Vec<_> = batch.iter().map(|c| c.text.as_str()).collect();
        let response = client
            .post(format!("{}/translate", base.trim_end_matches('/')))
            .bearer_auth(&token)
            .json(&json!({"target_language":"zh","texts":texts,"subtitle":true,"context":{"previous":previous,"next":next}}))
            .send()
            .await
            .map_err(|_| "翻译服务不可用")?;
        let bad = "翻译结果缺行或格式无效";
        let result: Batch = serde_json::from_slice(&body(response).await?).map_err(|_| bad)?;
        if result.translations.len() != batch.len() {
            return Err(bad);
        }
        previous = batch
            .iter()
            .zip(&result.translations)
            .skip(batch.len().saturating_sub(3))
            .map(|(cue, text)| (cue.text.clone(), text.clone()))
            .collect();
        for (cue, text) in batch.iter_mut().zip(result.translations) {
            if text.trim().is_empty()
                || text.len() > 4000
                || text.contains(['\0', '\r', '\n'])
                || text.contains("-->")
            {
                return Err(bad);
            }
            cue.text = text;
        }
    }
    Ok(())
}
