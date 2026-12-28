//! Preserve the original subtitle order and timeline across translation batches.
use crate::{
    db,
    deepseek::same_markup,
    library,
    subtitles::{Task, providers, setting},
};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use subtitle_core::{Cue, Work};
use tokio::time::{Duration, sleep};

mod progress;
#[cfg(test)]
mod tests;

const BATCH: usize = 12;

pub(super) async fn translate(pool: &db::Db, task: &Task, cues: &mut [Cue]) -> Work<bool> {
    let target = providers::target_language(&task.language);
    let unset = "请配置翻译服务地址和令牌";
    let url = setting("MYMEDIA_TRANSLATION_URL").ok_or(unset)?;
    let token = setting("MYMEDIA_TRANSLATION_TOKEN").ok_or(unset)?;
    let client = providers::client()
        .map_err(|_| "无法初始化翻译连接。请检查系统证书和网络配置后重启片屿")?;
    let key = task.auto_fill.then(|| {
        progress::identity(
            &task.file_id,
            &task.version,
            &task.language,
            [url.as_bytes(), token.as_bytes()],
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
        let texts: Vec<_> = batch.iter().map(|c| c.text.as_str()).collect();
        let next: Vec<_> = following.iter().take(2).map(|c| c.text.as_str()).collect();
        let request = json!({"target_language":target,"texts":texts,"subtitle":true,
                             "context":{"previous":previous,"next":next}});
        let stage = format!("翻译和校对字幕 {}/{}", start + batch.len(), total);
        let result = match send(pool, task, &stage, &client, &url, &token, &request).await {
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

#[derive(Deserialize)]
struct Reply {
    translations: Vec<String>,
    #[serde(default)]
    proofread: bool,
}

// Only retry explicit transient refusals. A timed-out POST may have succeeded.
async fn send(
    pool: &db::Db,
    task: &Task,
    stage: &str,
    client: &Client,
    url: &str,
    token: &str,
    request: &Value,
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
        let response = client
            .post(format!("{}/translate", url.trim_end_matches('/')))
            .bearer_auth(token)
            .timeout(Duration::from_secs(85))
            .json(request)
            .send()
            .await
            .map_err(|_| "翻译服务不可用")?;
        if matches!(response.status().as_u16(), 429 | 502..=504) {
            if wait != 3 {
                continue;
            }
            if task.auto_fill {
                return Err(providers::BUSY);
            }
        }
        let bad = "翻译结果缺行或格式无效";
        let reply: Reply =
            serde_json::from_slice(&providers::body(response).await?).map_err(|_| bad)?;
        if request["texts"].as_array().map(Vec::len) != Some(reply.translations.len()) {
            return Err(bad);
        }
        return Ok(reply);
    }
    Err(providers::BUSY)
}
