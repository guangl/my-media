//! A batch includes only dialogue and a small amount of adjacent context.
//! Its timestamps and order remain authoritative on this server.
use crate::{
    db, library,
    subtitles::{STALE, Task, YIELD, providers},
    translation_client::{Context, Endpoint, Failure, Reply, Request},
};
use regex::Regex;
use reqwest::Client;
use std::sync::{LazyLock, atomic::Ordering};
use subtitle_core::{Cue, Work};
use tokio::time::{Duration, sleep};

mod progress;
#[cfg(test)]
mod tests;

const BATCH: usize = 12;
// Four bisections isolate a single bad cue in a 12-line window. Limit the
// whole run too, so a broken translator cannot multiply every batch.
const WINDOW_SPLITS: usize = 4;
const JOB_SPLITS: usize = 8;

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
    let mut source = Translator {
        pool,
        task,
        client: &client,
        endpoint: &endpoint,
    };
    task.translating.store(task.auto_fill, Ordering::Relaxed);
    // A task owns a single translation. After the last successful batch keep
    // its publication protected too, even on a slow storage volume.
    batches(
        cues,
        target,
        key,
        task.auto_fill && !task.private,
        &mut source,
    )
    .await
}

trait Submit {
    fn submit(
        &mut self,
        stage: &str,
        request: &Request,
    ) -> impl Future<Output = Work<Result<Reply, Failure>>> + Send;
}

struct Translator<'a> {
    pool: &'a db::Db,
    task: &'a Task,
    client: &'a Client,
    endpoint: &'a Endpoint,
}

impl Translator<'_> {
    async fn permit(&self, stage: &str) -> Work<()> {
        let task = self.task;
        if task.yield_translation.load(Ordering::Relaxed) {
            return Err(YIELD);
        }
        task.stage(self.pool, stage).await?;
        if task.yield_translation.load(Ordering::Relaxed) {
            return Err(YIELD);
        }
        // Manual jobs may read a local private track without allowing egress.
        // Unlike an automatic job, their stage check does not require the marker.
        if task.private && !task.auto_fill && !library::private_auto_captions(&task.root) {
            return Err("私密库未启用台词翻译，已保留原文件");
        }
        Ok(())
    }
}

impl Submit for Translator<'_> {
    async fn submit(&mut self, stage: &str, request: &Request) -> Work<Result<Reply, Failure>> {
        self.permit(stage).await?;
        let result = self
            .endpoint
            .send_checked(self.client, request, async || self.permit(stage).await)
            .await;
        // Playback cannot turn an uncertain POST or a permanent refusal
        // into a request that will be submitted again on resume.
        if let Err(failure) = &result
            && (failure.message == YIELD || failure.can_switch())
            && self.task.yield_translation.load(Ordering::Relaxed)
        {
            return Err(YIELD);
        }
        Ok(result)
    }
}

async fn batches(
    cues: &mut [Cue],
    target: &str,
    key: Option<blake3::Hash>,
    adaptive: bool,
    source: &mut impl Submit,
) -> Work<bool> {
    let mut previous = Vec::new();
    let (mut start, mut proofread) = key
        .and_then(progress::take)
        .map(|saved| saved.restore(cues, &mut previous))
        .unwrap_or((0, true));
    let total = cues.len();
    let mut budget = if adaptive { JOB_SPLITS } else { 0 };
    let mut ends = Vec::with_capacity(WINDOW_SPLITS + 1);
    while start < total {
        // Resume at the exact unaccepted cue and realign at the original
        // batch boundary, even when the previous job stopped partway through.
        let boundary = ((start / BATCH + 1) * BATCH).min(total);
        let mut splits = 0;
        ends.push(boundary);
        while let Some(end) = ends.pop() {
            let (accepted, remaining) = cues.split_at_mut(start);
            let (batch, following) = remaining.split_at_mut(end - start);
            let mut request = Request {
                target_language: target.to_owned(),
                texts: batch.iter().map(|c| c.text.clone()).collect(),
                subtitle: true,
                context: Some(Context {
                    previous,
                    next: following.iter().take(2).map(|c| c.text.clone()).collect(),
                }),
                ..Request::default()
            };
            let stage = format!("翻译和校对字幕 {end}/{total}");
            let can_split = batch.len() > 1 && splits < WINDOW_SPLITS && budget > 0;
            let result = send(
                &request,
                key.is_some(),
                can_split,
                splits != 0,
                &stage,
                source,
            )
            .await;
            previous = request.context.take().unwrap().previous;
            let reply = match result {
                Ok(Some(reply)) => reply,
                Ok(None) => {
                    budget -= 1;
                    splits += 1;
                    ends.push(end);
                    ends.push(start + batch.len() / 2);
                    tracing::info!(start, end, "字幕批次返回异常，按原顺序缩批");
                    continue;
                }
                Err(error) => {
                    if let Some(key) = key
                        && (matches!(error, providers::BUSY | YIELD) || adaptive && error != STALE)
                    {
                        progress::suspend(key, accepted, proofread);
                    }
                    return Err(error);
                }
            };
            // No cue, context pair or review flag changes until every line in
            // this sub-batch has passed validation.
            proofread &= reply.proofread;
            let keep = 3usize.saturating_sub(batch.len());
            previous.drain(..previous.len().saturating_sub(keep));
            let skip = batch.len().saturating_sub(3);
            for (i, (cue, text)) in batch.iter_mut().zip(reply.translations).enumerate() {
                let original = std::mem::replace(&mut cue.text, text);
                if i >= skip {
                    previous.push((original, cue.text.clone()));
                }
            }
            start = end;
        }
    }
    Ok(proofread)
}

// None asks the caller to bisect the unmodified batch. Children never start
// their own immediate retry loop. A timed-out POST may already have succeeded.
async fn send(
    request: &Request,
    automatic: bool,
    can_split: bool,
    reduced: bool,
    stage: &str,
    source: &mut impl Submit,
) -> Work<Option<Reply>> {
    for wait in [0, 1, 3] {
        if wait != 0 {
            sleep(Duration::from_secs(wait)).await;
        }
        match source.submit(stage, request).await? {
            Ok(reply) => {
                if let Err(error) = validate(request, &reply) {
                    if can_split && wait == 0 && reply.retryable != Some(false) {
                        return Ok(None);
                    }
                    return Err(error);
                }
                return Ok(Some(reply));
            }
            Err(failure) if can_split && wait == 0 && failure.can_split_batch() => return Ok(None),
            Err(failure) if failure.retryable && !reduced && wait != 3 => continue,
            Err(failure) => {
                tracing::warn!(?failure, "字幕翻译失败，保留原文件");
                if automatic && failure.can_switch() {
                    return Err(providers::BUSY);
                }
                return Err(failure.message);
            }
        }
    }
    Err(providers::BUSY)
}

fn validate(request: &Request, reply: &Reply) -> Work<()> {
    for (source, text) in request.texts.iter().zip(&reply.translations) {
        if text.trim().is_empty()
            || text.len() > 4000
            || text.contains(['\0', '\r', '\n'])
            || text.contains("-->")
        {
            return Err(
                "字幕译文为空、过长或含换行和时间码。请让翻译服务逐条返回不超过 4000 字节的单行文本",
            );
        }
        if !same_markup(source, text) {
            return Err("字幕译文改动了样式标签。请检查翻译服务是否按原顺序保留 HTML 和 ASS 标记");
        }
    }
    Ok(())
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

struct Early<'a> {
    client: Client,
    endpoint: Endpoint,
    root: &'a str,
}
impl Submit for Early<'_> {
    async fn submit(&mut self, _stage: &str, request: &Request) -> Work<Result<Reply, Failure>> {
        if !library::private_auto_captions(self.root)
            || super::setting("MYMEDIA_PRIVATE_SUBTITLECAT").as_deref() != Some("1")
        {
            return Err(STALE);
        }
        Ok(self.endpoint.send(&self.client, request).await)
    }
}
pub(in crate::subtitles) async fn early(root: &str, locale: &str, cues: &mut [Cue]) -> Work<()> {
    let mut provider = Early {
        client: providers::client()?,
        endpoint: Endpoint::try_shared()?,
        root,
    };
    batches(
        cues,
        providers::target_language(locale),
        None,
        false,
        &mut provider,
    )
    .await?;
    Ok(())
}
