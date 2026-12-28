//! Bridge the task lease, local audio verifier and optional remote lookup.
use super::{
    local::Track,
    resolve::{Translation, skipped, validate},
    timing::{self, Inspector},
};
use crate::{
    infrastructure::{
        db,
        rpc::{
            self,
            mymedia::subtitles::v1::{LookupRequest, LookupResponse},
        },
        translation_client::translation_retries,
    },
    library,
    subtitles::{Task, host::snapshot, setting},
};
use std::{path::Path, time::Duration};
use subtitle_core::{
    Cue, Work,
    discovery::archive::Metadata,
    parse,
    providers::REJECTED,
    search::{self, Candidate, Fingerprints, Host, Resolver},
};

struct Lookup<'a> {
    pool: &'a db::Db,
    task: &'a Task,
    inspector: &'a mut Inspector,
    endpoint: Option<String>,
    allow_remote_translation: bool,
    policy: &'a mut Translation,
}

impl Host for Lookup<'_> {
    type Track = Track;
    fn remote(&self) -> bool {
        self.endpoint.is_some()
    }
    fn skip(&mut self, reason: &'static str) {
        skipped(self.inspector, reason)
    }
    async fn stage(&mut self, stage: &'static str) -> Work<()> {
        self.task.stage(self.pool, stage).await
    }
    async fn verify(&mut self, c: Candidate, by_title: bool) -> Work<Option<Track>> {
        validate(
            self.task,
            &c.label,
            c.matched,
            c.cues,
            self.inspector,
            by_title,
        )
        .await
    }

    async fn archive_metadata(&mut self, wait: bool) -> Work<Option<Metadata>> {
        snapshot::identity(self.pool, self.task, wait).await
    }

    async fn lookup(&mut self, input: Fingerprints, foreign: bool) -> Work<Vec<Candidate>> {
        let task = self.task;
        if task.private_media() || task.review || !task.valid() {
            return Ok(vec![]);
        }
        // An optional service-side copy is separate from the verified library
        // publication. Never expose media paths or reuse a previous task's name.
        let token = setting("MYMEDIA_SUBTITLES_OUTPUT_TOKEN").unwrap_or_default();
        let export =
            !token.is_empty() && setting("MYMEDIA_SUBTITLES_EXPORT").as_deref() == Some("1");
        // A local translator is not required when the subtitle service
        // has its own. An already verified fallback still wins over a new translation.
        let translate = self.allow_remote_translation
            && !token.is_empty()
            && setting("MYMEDIA_SUBTITLES_TRANSLATE").as_deref() == Some("1");
        let destination = if export {
            let id = blake3::hash(
                format!(
                    "{}:{}:{}:{}",
                    task.file_id, task.version, task.language, task.lease
                )
                .as_bytes(),
            );
            format!("{id}.srt")
        } else {
            String::new()
        };
        let request = LookupRequest {
            destination,
            translate,
            retries: translate.then(translation_retries).flatten(),
            opensubtitles_hash: input.open_hash,
            shooter_hash: input.shooter_hash,
            size: input.size,
            language: task.language.clone(),
            duration: task.duration,
            allow_foreign: foreign,
            ..Default::default()
        };
        let response: LookupResponse = rpc::call_with(
            self.endpoint.as_deref().ok_or(REJECTED)?,
            "/mymedia.subtitles.v1.SubtitlesService/Lookup",
            &request,
            if export || translate { &token } else { "" },
            Duration::from_secs(if translate { 1800 } else { 75 }),
        )
        .await
        .map_err(|_| subtitle_core::providers::UNAVAILABLE)?;
        decode(response)
    }
}

impl Resolver for Lookup<'_> {
    type Check = timing::Check;
    async fn can_verify_japanese(&mut self) -> bool {
        timing::can_verify_japanese().await
    }
    async fn inspect_private(&mut self, original: bool, cues: &[Cue]) -> Work<Option<Self::Check>> {
        if original {
            self.inspector.japanese(self.task, cues).await
        } else {
            self.inspector
                .by_title(self.task, cues, &self.task.language)
                .await
        }
    }
    fn accepts(&mut self, matched: bool) -> bool {
        self.policy.accepts(matched)
    }
    fn track(cues: Vec<Cue>, check: Self::Check, matched: bool) -> Track {
        Track {
            cues,
            check,
            matched,
        }
    }
}

fn decode(response: LookupResponse) -> Work<Vec<Candidate>> {
    if response.candidates.len() > 3 {
        return Err(REJECTED);
    }
    response
        .candidates
        .into_iter()
        .map(|track| {
            if track.label.is_empty()
                || track.label.len() > 64
                || track.label.chars().any(char::is_control)
                || track.source.len() > 120
                || track.source.chars().any(char::is_control)
                || track.srt.len() > 4 * 1024 * 1024
            {
                return Err(REJECTED);
            }
            Ok(Candidate {
                label: track.label,
                matched: track.matched,
                cues: parse(track.srt.as_bytes())?,
                source: track.source,
            })
        })
        .collect()
}

pub(super) async fn find(
    pool: &db::Db,
    t: &Task,
    local: Option<Track>,
    inspector: &mut Inspector,
    policy: &mut Translation,
) -> Work<Option<(Track, String)>> {
    let auto = search::enabled(
        setting("MYMEDIA_AUTO_SUBTITLE_SOURCES").as_deref(),
        setting("MYMEDIA_SUBSCRIPTIONS_STATE").is_some()
            || setting("QB_URL").is_some()
            || setting("XUNLEI_PRIMARY").as_deref() == Some("1")
            || setting("MYMEDIA_SUBSCRIPTIONS_URL").is_some()
                && setting("MYMEDIA_SUBSCRIPTIONS_TOKEN").is_some(),
        t.auto_fill && !t.private_media() && library::subscription_root(Path::new(&t.root)),
    );
    let scope = policy.scope(local.is_some());
    let mut host = Lookup {
        pool,
        task: t,
        inspector,
        policy,
        endpoint: setting("MYMEDIA_SUBTITLES_URL"),
        allow_remote_translation: scope != search::Scope::HaveFallback,
    };
    search::resolve(t, auto, scope, local, &mut host).await
}

#[cfg(test)]
#[path = "../../../../tests/app/subtitles/process/discover/tests.rs"]
mod tests;
