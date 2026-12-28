use super::super::{Action, File, Item};
use super::{
    changed,
    companions::{Sidecars, related},
    failed,
    naming::{destination, episode_destination},
};
use crate::{
    infrastructure::db::{Result, invalid},
    library, media,
};
use media_organizer_core::{
    disk::{Batch, Destination},
    naming,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Template,
    Intake,
    Rename,
}

pub(in crate::ingestion::files) fn rename(items: Vec<Item>) -> Result<Vec<File>> {
    build_plan(items, Action::Move, 0, Layout::Rename, &HashMap::new())
}

pub(in crate::ingestion::files) fn intake(mut items: Vec<Item>, root: usize) -> Result<Vec<File>> {
    let [item] = items.as_mut_slice() else {
        return Err(changed());
    };
    if naming::default_intake(&item.naming) {
        item.naming = naming::intake_template(&item.episode).into();
        build_plan(items, Action::Move, root, Layout::Intake, &HashMap::new())
    } else {
        build_plan(items, Action::Move, root, Layout::Template, &HashMap::new())
    }
}

pub(in crate::ingestion::files) fn plan(
    items: Vec<Item>,
    action: Action,
    root: usize,
    planned: &HashMap<String, PathBuf>,
) -> Result<Vec<File>> {
    build_plan(items, action, root, Layout::Template, planned)
}

fn build_plan(
    items: Vec<Item>,
    action: Action,
    root: usize,
    layout: Layout,
    planned: &HashMap<String, PathBuf>,
) -> Result<Vec<File>> {
    let intake = layout == Layout::Intake;
    let mut batch = Batch::default();
    let mut cache = Sidecars::new();
    for item in items {
        if !item.valid
            || library::check_root(item.root.to_str().ok_or_else(changed)?).is_none()
            || !item.path.starts_with(&item.root)
            || !media::same(item.path.to_str().ok_or_else(changed)?, &item.fingerprint)
        {
            return Err(changed());
        }
        let dest = if action == Action::Delete {
            Destination::Delete
        } else if layout == Layout::Rename {
            Destination::Rename(super::naming::release(&item, false)?)
        } else {
            let dir = item
                .roots
                .get(root)
                .and_then(|s| library::check_root(s))
                .ok_or_else(changed)?;
            let mut base = match naming::destination_plan(
                intake,
                &item.season,
                &item.episode,
                &item.path,
                planned.get(&item.id).map(PathBuf::as_path),
            )
            .map_err(invalid)?
            {
                naming::Destination::Season(season, stem) => {
                    episode_destination(&item, &dir, season, stem)?
                }
                naming::Destination::Planned(path) => dir.join(path),
                naming::Destination::Default => destination(&item, &dir, intake)?,
            };
            if naming::flat(&item.naming) {
                let ext = item
                    .path
                    .extension()
                    .and_then(|s| s.to_str())
                    .ok_or_else(changed)?;
                let candidate = |base: &Path| {
                    dir.join(format!(
                        "{}.{ext}",
                        base.file_name().unwrap().to_string_lossy()
                    ))
                };
                let target = candidate(&base);
                if naming::conflict(target == item.path, batch.contains_target(&target), || {
                    target.try_exists()
                })
                .map_err(failed)?
                {
                    base = dir.join(
                        naming::disambiguate(
                            &base.file_name().unwrap().to_string_lossy(),
                            &item.id,
                        )
                        .map_err(invalid)?,
                    );
                }
            }
            Destination::Organize(base)
        };
        let members = related(
            &item,
            naming::companions(
                layout != Layout::Template,
                action == Action::Delete,
                &item.naming,
            ),
            &mut cache,
        )?;
        batch = batch
            .add(&item.path, Some(item.id.clone()), members, dest)
            .map_err(|error| invalid(&error))?;
    }
    batch.finish().map_err(|error| invalid(&error))
}
