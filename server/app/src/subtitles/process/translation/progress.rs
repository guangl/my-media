//! For a busy translator or interrupted task, retain only a validated prefix.
//! Reuse requires the exact file, language, endpoint, credentials and full cue
//! list (including following context). Nothing is added to the media or DB.
use blake3::{Hash, Hasher};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};
use subtitle_core::Cue;

const TTL: Duration = Duration::from_secs(2 * 3600);
const MAX_JOBS: usize = 8;
const MAX_BYTES: usize = 1024 * 1024;

static PENDING: Mutex<VecDeque<Progress>> = Mutex::new(VecDeque::new());

pub(super) struct Progress {
    key: Hash,
    saved: Instant,
    previous: Vec<String>,
    reviewed: bool,
}

pub(super) fn identity(
    file: &str,
    version: &str,
    locale: &str,
    endpoint: [&[u8]; 4],
    cues: &[Cue],
) -> Hash {
    let mut hasher = Hasher::new();
    let mut part = |bytes: &[u8]| {
        hasher.update(&bytes.len().to_le_bytes()).update(bytes);
    };
    for value in [file.as_bytes(), version.as_bytes(), locale.as_bytes()]
        .into_iter()
        .chain(endpoint)
    {
        part(value);
    }
    for cue in cues {
        part(&cue.start.to_le_bytes());
        part(&cue.end.to_le_bytes());
        part(cue.text.as_bytes());
    }
    hasher.finalize()
}

pub(super) fn suspend(key: Hash, prefix: &[Cue], reviewed: bool) {
    if prefix.is_empty() || prefix.iter().map(|c| c.text.len()).sum::<usize>() > MAX_BYTES {
        return;
    }
    let value = Progress {
        key,
        saved: Instant::now(),
        previous: prefix.iter().map(|c| c.text.clone()).collect(),
        reviewed,
    };
    if let Ok(mut pending) = PENDING.lock() {
        pending.retain(|p| p.key != key && p.saved.elapsed() < TTL);
        if pending.len() >= MAX_JOBS {
            pending.pop_front();
        }
        pending.push_back(value);
    }
}

pub(super) fn take(key: Hash) -> Option<Progress> {
    let mut pending = PENDING.lock().ok()?;
    pending.retain(|p| p.saved.elapsed() < TTL);
    let index = pending.iter().position(|p| p.key == key)?;
    pending.remove(index)
}

impl Progress {
    pub(super) fn restore(
        self,
        cues: &mut [Cue],
        context: &mut Vec<(String, String)>,
    ) -> (usize, bool) {
        let count = self.previous.len();
        let mut originals = cues.iter_mut().zip(self.previous);
        for (cue, text) in originals.by_ref().take(count.saturating_sub(3)) {
            cue.text = text;
        }
        for (cue, text) in originals {
            context.push((std::mem::replace(&mut cue.text, text.clone()), text));
        }
        (count, self.reviewed)
    }
}
