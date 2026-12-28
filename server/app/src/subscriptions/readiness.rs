use super::{Delivery, localization::localized};
use crate::media::{self, language};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf};
use tokio::sync::mpsc::Sender;

// The query returns only readiness evidence. Keep all reasons on an allowlist:
// catalogue notes, worker failures, paths and subtitle contents are private.
#[derive(Deserialize)]
pub(super) struct Evidence {
    pub(super) index: usize,
    poster: Option<String>,
    path: String,
    fingerprint: String,
    kind: String,
    season: String,
    episode: String,
    available: bool,
    organizing: bool,
    video: bool,
    audio: bool,
    scrape: String,
    language: String,
    labels: BTreeMap<String, String>,
    target: bool,
    subtitles: Option<String>,
    translating: bool,
}

pub(super) fn pending(stage: &'static str, reason: &'static str) -> Value {
    json!({"ready":false,"stage":stage,"reason":reason})
}

impl Evidence {
    pub(super) fn movie_poster(&self, job: &Delivery) -> Option<&str> {
        if self.available && self.kind == job.kind && matches!(self.kind.as_str(), "movie" | "av") {
            return self
                .poster
                .as_deref()
                .filter(|url| crate::poster::is_poster(url));
        }
        None
    }

    // Receipt matching deliberately tolerates renames. Playback requires the
    // full current version. Only report changes for the unique catalogue path,
    // never for a path supplied by the subscription service or a caller.
    pub(super) fn verify_file(&mut self, changes: Option<&Sender<PathBuf>>) {
        if !self.available || self.organizing || self.scrape != "done" || !self.target {
            return;
        }
        if !media::same(&self.path, &self.fingerprint) {
            self.available = false;
            if let Some(changes) = changes {
                // Coalescing, watch settings and periodic reconciliation all
                // belong to the scanner. A full queue must not block playback.
                let _ = changes.try_send(PathBuf::from(&self.path));
            }
        }
    }

    pub(super) fn verify_text(&mut self) {
        let locale = language::tag(&self.language);
        if self.scrape == "done"
            && !locale.is_empty()
            && self
                .labels
                .iter()
                .any(|(key, text)| !localized(locale, key, text))
        {
            self.scrape = "translation".into();
        }
        self.labels.clear();
    }

    pub(super) fn check(&self, job: &Delivery) -> Value {
        if self.kind != job.kind {
            return pending("awaiting_catalog", "媒体库类型与订阅不符，需核对");
        }
        if self.organizing {
            return pending("organizing", "等待完成入库整理或复核文件操作");
        }
        if !self.available {
            return pending("media", "文件或媒体库当前不可播放");
        }
        if !self.video {
            return pending("media", "尚未确认有效视频和时长");
        }
        if !self.audio {
            return pending("media", "尚未确认有效音轨");
        }
        if let Some((season, number)) = job.episode
            && (self.season.parse::<u64>() != Ok(season)
                || self.episode.parse::<u64>() != Ok(number))
        {
            return pending("metadata", "媒体库季集编号与订阅不符，需核对");
        }
        match self.scrape.as_str() {
            "done" => {}
            "paused" => return pending("metadata", "资料采集已暂停"),
            "cancelled" => return pending("metadata", "资料采集已取消"),
            "failed" => return pending("metadata", "资料采集失败，等待复查"),
            "running" => return pending("metadata", "正在采集作品资料"),
            "missing" => return pending("metadata", "标题或简介待补全"),
            "episode" => return pending("metadata", "分集资料待补全或复查"),
            "translation" => return pending("translation", "资料待翻译为媒体库语言"),
            "unconfirmed" => return pending("metadata", "作品匹配尚未确认"),
            _ => return pending("metadata", "等待采集作品资料"),
        }
        let locale = language::tag(&self.language);
        if locale.is_empty() {
            return pending("subtitles", "媒体库字幕语言尚未确认");
        }
        match self.subtitles.as_deref() {
            Some("failed") if self.translating => {
                pending("translation", "字幕翻译或校对失败，等待复查")
            }
            Some("queued" | "retrying") if self.translating => {
                pending("translation", "等待字幕翻译重试")
            }
            Some("retrying") => pending("subtitles", "字幕尚未通过验收，等待自动重试"),
            Some("failed") => pending("subtitles", "字幕处理失败，等待复查"),
            Some("paused") => pending("subtitles", "字幕处理已暂停"),
            Some("cancelled") => pending("subtitles", "字幕处理已取消"),
            Some("running") if self.translating => pending("translation", "正在翻译或校对字幕"),
            Some("running") => pending("subtitles", "正在核对或补齐字幕"),
            Some("done") | None if self.target => {
                json!({"ready":true,"stage":"ready","reason":"媒体库已就绪"})
            }
            Some("done") | None => pending("subtitles", "尚未确认媒体库语言字幕"),
            _ => pending("subtitles", "等待字幕处理"),
        }
    }
}
