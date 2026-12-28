//! A batch includes only dialogue and a small amount of adjacent context.
//! Its timestamps and order remain authoritative on this server.
use crate::{
    db, library,
    subtitles::{Task, providers},
    translation_client::{Context, Endpoint, Reply, Request},
};
use regex::Regex;
use reqwest::Client;
use std::sync::LazyLock;
use subtitle_core::{Cue, Work};
use tokio::time::{Duration, sleep};

mod progress;
#[cfg(test)]
mod tests;

const BATCH: usize = 12;

pub(super) async fn translate(pool: &db::Db, task: &Task, cues: &mut [Cue]) -> Work<bool> {
    let target = providers::target_language(&task.language);
    let endpoint = Endpoint::try_shared()?.with_standby(task.auto_fill && !task.private);
    let client = providers::client()
        .map_err(|_| "无法初始化翻译连接。请检查系统证书和网络配置后重启片屿")?;
    let key = task.auto_fill.then(|| {
        progress::identity(
            &task.file_id,
            &task.version,
            &task.language,
            endpoint.cache_identity(),
            cues,
        )
    });
    let mut previous = Vec::new();
    let (first, mut proofread) = key
        .and_then(progress::take)
        .map(|saved| saved.restore(cues, &mut previous))
        .unwrap_or((0, true));
    let total = cues.len();
    for start in (first..total).step_by(BATCH) {
        let (accepted, remaining) = cues.split_at_mut(start);
        let (batch, following) = remaining.split_at_mut(remaining.len().min(BATCH));
        let request = Request {
            target_language: target.to_owned(),
            texts: batch.iter().map(|c| c.text.clone()).collect(),
            subtitle: true,
            context: Some(Context {
                previous,
                next: following.iter().take(2).map(|c| c.text.clone()).collect(),
            }),
            ..Request::default()
        };
        let stage = format!("翻译和校对字幕 {}/{}", start + batch.len(), total);
        let result = match send(pool, task, &stage, &client, &endpoint, &request).await {
            Err(providers::BUSY) => {
                if let Some(key) = key {
                    progress::suspend(key, accepted, proofread);
                }
                return Err(providers::BUSY);
            }
            result => result?,
        };
        proofread &= result.proofread;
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
                return Err(
                    "字幕译文为空、过长或含换行和时间码。请让翻译服务逐条返回不超过 4000 字节的单行文本",
                );
            }
            if !same_markup(&cue.text, &text) {
                return Err(
                    "字幕译文改动了样式标签。请检查翻译服务是否按原顺序保留 HTML 和 ASS 标记",
                );
            }
            cue.text = text;
        }
    }
    Ok(proofread)
}

// Only retry explicit transient refusals. A timed-out POST may have succeeded.
async fn send(
    pool: &db::Db,
    task: &Task,
    stage: &str,
    client: &Client,
    endpoint: &Endpoint,
    request: &Request,
) -> Work<Reply> {
    for wait in [0, 1, 3] {
        if wait != 0 {
            sleep(Duration::from_secs(wait)).await;
        }
        task.stage(pool, stage).await?;
        // Manual jobs may read a local private track without allowing egress.
        // Unlike an automatic job, their stage check does not require the marker.
        if task.private && !task.auto_fill && !library::private_auto_captions(&task.root) {
            return Err("私密库未启用台词翻译，已保留原文件");
        }
        match endpoint
            .send_checked(client, request, async || task.stage(pool, stage).await)
            .await
        {
            Ok(result) => return Ok(result),
            Err(failure) if failure.retryable && wait != 3 => continue,
            Err(failure) => {
                tracing::warn!(?failure, "字幕翻译失败，保留原文件");
                if task.auto_fill && failure.can_switch() {
                    return Err(providers::BUSY);
                }
                return Err(failure.message);
            }
        }
    }
    Err(providers::BUSY)
}

// External translation services may drop or reorder HTML and ASS controls.
fn same_markup(source: &str, translated: &str) -> bool {
    static MARKUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</?(?:i|u|b|font|s|br)\b[^>]*>|\{\\[^}]*\}").unwrap());
    MARKUP
        .find_iter(source)
        .map(|m| m.as_str())
        .eq(MARKUP.find_iter(translated).map(|m| m.as_str()))
}
