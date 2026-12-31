//! A batch includes only dialogue and a small amount of adjacent context.
//! Its timestamps and order remain authoritative on this server.
use super::repetition;
use crate::{
    infrastructure::db,
    infrastructure::translation_client::{
        Context, Endpoint, Failure, Reply, Request, translation_retries,
    },
    library,
    subtitles::{STALE, Task, YIELD, setting},
};
use reqwest::Client;
use std::sync::atomic::Ordering;
use subtitle_core::{
    Cue, Work,
    captions::{apply_translation, validate_translation},
    providers,
};
use tokio::sync::OnceCell;
use tokio::time::{Duration, sleep};
use translation_core::{Batches, NEXT, Rejection, Transport};

mod progress;
#[cfg(test)]
#[path = "../../../../../tests/app/subtitles/process/translation/tests.rs"]
mod tests;

// Share only the connection pool. Each request still resolves its own
// credentials, fallback policy, target language and dialogue context.
async fn translation_client() -> Work<&'static Client> {
    static CLIENT: OnceCell<Client> = OnceCell::const_new();
    CLIENT
        .get_or_try_init(|| async { providers::client() })
        .await
}

pub(super) async fn translate(pool: &db::Db, task: &Task, cues: &mut [Cue]) -> Work<bool> {
    let target = providers::target_language(&task.language);
    let public_automatic = task.auto_fill && !task.private;
    let endpoint = Endpoint::try_shared()?.with_standby(public_automatic);
    let client = translation_client()
        .await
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
        client,
        endpoint: &endpoint,
    };
    task.translating.store(task.auto_fill, Ordering::Relaxed);
    // A task owns a single translation. After the last successful batch keep
    // its publication protected too, even on a slow storage volume.
    batches(cues, target, key, public_automatic, &mut source).await
}

trait Submit: Send {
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
    let (start, mut proofread) = key
        .and_then(progress::take)
        .map(|saved| saved.restore(cues, &mut previous))
        .unwrap_or((0, true));
    let total = cues.len();
    let mut plan = Batches::new(total, start, adaptive);
    while let Some(window) = plan.current() {
        let (start, end) = (window.start, window.end);
        let (accepted, remaining) = cues.split_at_mut(start);
        let (batch, following) = remaining.split_at_mut(end - start);
        let mut request = Request {
            retries: translation_retries(),
            target_language: target.to_owned(),
            texts: batch.iter().map(|c| c.text.clone()).collect(),
            subtitle: true,
            context: Some(Context {
                previous,
                next: following
                    .iter()
                    .take(NEXT)
                    .map(|c| c.text.clone())
                    .collect(),
            }),
            ..Request::default()
        };
        let stage = format!("翻译和校对字幕 {end}/{total}");
        let result = window
            .submit(&mut Submission {
                request: &request,
                automatic: key.is_some(),
                stage: &stage,
                source,
                accepted,
                batch,
            })
            .await;
        previous = request.context.take().unwrap().previous;
        let reply = match result {
            Ok(Some(reply)) => reply,
            Ok(None) => {
                plan.split();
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
        apply_translation(batch, reply.translations, &mut previous);
        plan.accept();
    }
    Ok(proofread)
}

// None asks the caller to bisect the unmodified batch. Children never start
// their own immediate retry loop. A timed-out POST may already have succeeded.
struct Submission<'a, S> {
    request: &'a Request,
    automatic: bool,
    stage: &'a str,
    source: &'a mut S,
    accepted: &'a [Cue],
    batch: &'a [Cue],
}

impl<S: Submit> Transport for Submission<'_, S> {
    type Value = Reply;
    type Error = &'static str;
    async fn attempt(&mut self, delay: Duration) -> Result<Reply, Rejection<&'static str>> {
        if !delay.is_zero() {
            sleep(delay).await;
        }
        let submitted = self
            .source
            .submit(self.stage, self.request)
            .await
            .map_err(|error| Rejection {
                error,
                retry: false,
                split: false,
            })?;
        match submitted {
            Ok(reply) => {
                validate_translation(&self.request.texts, &reply.translations).map_err(
                    |error| Rejection {
                        error,
                        split: reply.retryable != Some(false),
                        retry: false,
                    },
                )?;
                if repetition::detected(
                    self.accepted,
                    self.batch
                        .iter()
                        .zip(reply.translations.iter().map(String::as_str)),
                ) {
                    return Err(Rejection {
                        error: repetition::TRANSLATION,
                        split: reply.retryable != Some(false),
                        retry: false,
                    });
                }
                Ok(reply)
            }
            Err(failure) => {
                let split = failure.can_split_batch();
                let retry = failure.can_repeat();
                if !split && !retry {
                    tracing::warn!(?failure, "字幕翻译失败，保留原文件");
                }
                let error = if self.automatic && failure.can_switch() {
                    providers::BUSY
                } else {
                    failure.message
                };
                Err(Rejection {
                    error,
                    split,
                    retry,
                })
            }
        }
    }
}

struct Early<'a> {
    client: Client,
    endpoint: Endpoint,
    root: &'a str,
}
impl Submit for Early<'_> {
    async fn submit(&mut self, _stage: &str, request: &Request) -> Work<Result<Reply, Failure>> {
        if !library::private_auto_captions(self.root)
            || setting("MYMEDIA_PRIVATE_SUBTITLECAT").as_deref() != Some("1")
        {
            return Err(STALE);
        }
        Ok(self.endpoint.send(&self.client, request).await)
    }
}
pub(in crate::subtitles) async fn early(root: &str, locale: &str, cues: &mut [Cue]) -> Work<()> {
    let mut provider = Early {
        client: translation_client().await?.clone(),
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
