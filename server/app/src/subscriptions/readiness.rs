use crate::media;
use metadata_providers::localization::quality::localized;
use serde_json::Value;
use std::path::PathBuf;
pub(super) use subscription_core::readiness::Evidence;
use subtitle_core::language;
use tokio::sync::mpsc::Sender;

pub(super) fn prepare(v: &mut Value) {
    metadata_providers::fields::readiness(v);
    language::readiness(v);
    subscription_core::readiness::prepare(v);
}
pub(super) trait Verify {
    fn verify_file(&mut self, changes: Option<&Sender<PathBuf>>);
    fn verify_text(&mut self);
}
impl Verify for Evidence {
    // Receipt matching deliberately tolerates renames. Playback requires the
    // full current version. Only report changes for the unique catalogue path,
    // never for a path supplied by the subscription service or a caller.
    fn verify_file(&mut self, changes: Option<&Sender<PathBuf>>) {
        if !self.needs_file_check() {
            return;
        }
        if !media::same(&self.path, &self.fingerprint) {
            self.unavailable();
            if let Some(changes) = changes {
                // Coalescing, watch settings and periodic reconciliation all
                // belong to the scanner. A full queue must not block playback.
                let _ = changes.try_send(PathBuf::from(&self.path));
            }
        }
    }

    fn verify_text(&mut self) {
        self.assess_text(language::tag(&self.language), localized);
    }
}
