//! Adapt the library's active mounts, playback and extraction state to the organizer.
use super::{File, Plan};
use crate::{
    infrastructure::{
        db::{Result, invalid},
        resources,
    },
    library,
};
use media_organizer_core::disk::{self, Scope};
pub(crate) use naming::validate_template;
pub(in crate::ingestion::files) use planning::{intake, plan, rename};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) mod companions;
pub(super) mod naming;
mod planning;

fn failed<T>(_: T) -> connectrpc::ConnectError {
    invalid("文件不可用或权限不足，操作已中止")
}
fn changed() -> connectrpc::ConnectError {
    invalid("文件或目录已变化，请重新预览")
}
fn scope<'a>(plan: &'a Plan, protected: &'a [PathBuf]) -> Scope<'a> {
    Scope {
        roots: &plan.roots,
        protected,
        available: |root| library::check_root(root).is_some(),
        in_use: resources::in_use,
    }
}

pub(super) fn destination_dir(dest: &Path) -> Result<(PathBuf, u64, u64)> {
    disk::destination_dir(dest).map_err(|error| invalid(&error))
}
pub(super) fn check_plan(plan: &Plan, protected: &[PathBuf]) -> Result<()> {
    for file in &plan.files {
        if let Some(track) = &file.track {
            track.validate(protected)?;
        }
    }
    scope(plan, protected)
        .check_plan(plan.action, &plan.files)
        .map_err(|error| invalid(&error))
}

pub(super) fn apply(
    plan: &Plan,
    file: &File,
    protected: &[PathBuf],
    stage: &str,
    output: Option<tempfile::NamedTempFile>,
) -> Result<File> {
    if let Some(track) = &file.track {
        track.validate(protected)?;
    }
    scope(plan, protected)
        .apply(plan.action, file, stage, output)
        .map_err(|error| invalid(&error))
}
pub(super) fn verify_deleted(plan: &Plan) -> Result<()> {
    disk::verify_deleted(&plan.files).map_err(|error| invalid(&error))
}
pub(crate) fn retire_caption(path: &Path, before: &fs::Metadata) -> Result<()> {
    disk::retire_caption(path, before).map_err(|error| invalid(&error))
}
pub(super) fn retire_delivery(plan: &Plan) {
    disk::retire_delivery(&plan.files, &plan.roots, library::subscription_root)
}
