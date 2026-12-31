//! Detect sustained loops in machine output. Never filter individual lines:
//! dropping duplicates would silently leave the missing dialogue untranslated.
use regex::Regex;
use std::sync::LazyLock;
use subtitle_core::Cue;

pub(in crate::subtitles) const SPEECH: &str = "本地转写持续重复，已停止生成字幕";
pub(in crate::subtitles) const TRANSLATION: &str = "字幕译文持续重复，未写入";

const MAX_RUN: usize = 24;
const MAX_GAP_MS: i64 = 5_000;

fn normalized(text: &str) -> String {
    static STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>|\{\\[^}]*\}").unwrap());
    STYLE
        .replace_all(text, "")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

// Include the tail of the accepted prefix so neither a batch boundary nor
// resuming a checkpoint resets a run. Only count distinct points in time.
pub(super) fn detected<'a>(
    prefix: &'a [Cue],
    incoming: impl Iterator<Item = (&'a Cue, &'a str)>,
) -> bool {
    let tail = &prefix[prefix.len().saturating_sub(MAX_RUN - 1)..];
    let mut previous = String::new();
    let mut count = 0;
    let mut first = 0;
    let mut start = 0;
    let mut end = 0;
    for (cue, text) in tail.iter().map(|c| (c, c.text.as_str())).chain(incoming) {
        let line = normalized(text);
        if line.is_empty() || line != previous || cue.start - end > MAX_GAP_MS {
            count = 1;
            first = cue.start;
            previous = line;
        } else if cue.start > start {
            count += 1;
            let span = cue.end - first;
            // Short interjections, counting and cheering often repeat legitimately.
            if count >= MAX_RUN
                || count >= 12 && span >= 24_000
                || count >= 6 && span >= 12_000 && previous.chars().count() >= 4
            {
                return true;
            }
        }
        start = cue.start;
        end = cue.end;
    }
    false
}

#[cfg(test)]
#[path = "../../../../../tests/app/subtitles/process/repetition/tests.rs"]
mod tests;
