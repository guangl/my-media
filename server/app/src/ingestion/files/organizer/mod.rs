//! The organizer can propose relative names and version advice. It cannot supply
//! roots, file identities, selection revisions or executable file operations.
use super::{Action, Item, disk::naming::release};
use crate::infrastructure::{
    db::{Result, invalid},
    rpc::{
        compute,
        mymedia::organizer::v1::{
            Candidate, CompareRequest, CompareResponse, DestinationsRequest, DestinationsResponse,
            Group, Release,
        },
    },
};
use connectrpc::ConnectError;
use media_organizer_core::{compare, edition_hint, naming};
use serde_json::{Value, json};
use std::{collections::HashMap, env, path::PathBuf};

const COMPARE: &str = "/mymedia.organizer.v1.OrganizerService/Compare";
const DESTINATIONS: &str = "/mymedia.organizer.v1.OrganizerService/Destinations";

fn endpoint() -> Option<String> {
    env::var("MYMEDIA_ORGANIZER_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
}

fn malformed() -> ConnectError {
    ConnectError::data_loss("整理服务返回的结果与请求不符")
}

pub(super) async fn destinations(
    items: &[Item],
    action: Action,
    intake: bool,
) -> Result<HashMap<String, PathBuf>> {
    let Some(base) = endpoint()
        .filter(|_| !intake && matches!(action, Action::Move | Action::Link | Action::Copy))
    else {
        return Ok(HashMap::new());
    };
    // Private naming and already-delivered releases use the local intake policy.
    let public: Vec<_> = items.iter().filter(|item| !item.preserve_stem).collect();
    if public.is_empty() {
        return Ok(HashMap::new());
    }
    remote_names(&base, &public).await
}

async fn remote_names(base: &str, items: &[&Item]) -> Result<HashMap<String, PathBuf>> {
    let releases = items
        .iter()
        .map(|item| {
            if !item.valid || !item.path.starts_with(&item.root) {
                return Err(invalid("文件或目录已变化，请重新预览"));
            }
            let row = release(item, false)?;
            Ok(Release {
                original: row.original.into(),
                title: row.title.into(),
                season: row.season.into(),
                episode: row.episode.into(),
                quality: row.quality.into(),
                year: row.year.into(),
                naming: row.naming.into(),
                tmdb_id: row.tmdb_id.map(str::to_owned),
                parent: row
                    .parent
                    .and_then(|p| p.to_str())
                    .unwrap_or_default()
                    .into(),
                ..Default::default()
            })
        })
        .collect::<Result<_>>()?;
    let Some(reply) = compute::<_, DestinationsResponse>(
        base,
        DESTINATIONS,
        &DestinationsRequest {
            releases,
            ..Default::default()
        },
    )
    .await
    .map_err(ConnectError::unavailable)?
    else {
        // An empty override map makes disk::plan use the pinned naming rules.
        return Ok(HashMap::new());
    };
    if reply.paths.len() != items.len() {
        return Err(malformed());
    }
    items
        .iter()
        .zip(reply.paths)
        .map(|(item, path)| {
            let path = checked_path(&path, &item.naming)?;
            Ok((item.id.clone(), path))
        })
        .collect()
}

// Validate raw components before Path normalizes empty segments and ".".
fn checked_path(relative: &str, template: &str) -> Result<PathBuf> {
    naming::validate_template(template).map_err(invalid)?;
    let depth = relative.split('/').count();
    if depth > 6 || (template.starts_with("{flat}") && depth != 1) {
        return Err(malformed());
    }
    for part in relative.split('/') {
        if part.trim() != part || naming::component(part).is_err() {
            return Err(malformed());
        }
    }
    Ok(PathBuf::from(relative))
}

pub(super) async fn analyze(groups: &mut [Value]) -> Result<()> {
    if let Some(base) = endpoint().filter(|_| !groups.is_empty()) {
        remote_compare(&base, groups).await
    } else {
        compare(groups);
        Ok(())
    }
}

fn select(input: &Value, keys: &[&str]) -> serde_json::Map<String, Value> {
    keys.iter()
        .filter_map(|key| input.get(*key).map(|value| ((*key).into(), value.clone())))
        .collect()
}

fn candidate(file: &Value) -> Candidate {
    let info = &file["info"];
    let mut probe = select(
        info,
        &[
            "duration",
            "width",
            "height",
            "video",
            "hdr",
            "chinese",
            "sidecar",
            "trackLabels",
        ],
    );
    if let Some(tracks) = info["tracks"].as_array() {
        let fields = ["kind", "language", "codec", "channels", "rate", "bitrate"];
        let tracks = tracks
            .iter()
            .map(|track| Value::Object(select(track, &fields)))
            .collect();
        probe.insert("tracks".into(), Value::Array(tracks));
    }
    Candidate {
        name: file["path"]
            .as_str()
            .and_then(edition_hint)
            .unwrap_or_default()
            .into(),
        bytes: file["bytes"].as_u64().unwrap_or_default(),
        damaged: file["problem"] != "",
        info_json: Value::Object(probe).to_string(),
        ..Default::default()
    }
}

async fn remote_compare(base: &str, groups: &mut [Value]) -> Result<()> {
    let request = CompareRequest {
        groups: groups
            .iter()
            .map(|group| Group {
                kind: group["kind"].as_str().unwrap_or_default().into(),
                files: group["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(candidate)
                    .collect(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let Some(response) = compute::<_, CompareResponse>(base, COMPARE, &request)
        .await
        .map_err(ConnectError::unavailable)?
    else {
        compare(groups);
        return Ok(());
    };
    if response.groups.len() != groups.len() {
        return Err(malformed());
    }
    for (group, returned) in groups.iter_mut().zip(response.groups) {
        let files = group["files"].as_array_mut().ok_or_else(malformed)?;
        if returned.files.len() != files.len() {
            return Err(malformed());
        }
        for (file, advice) in files.iter_mut().zip(returned.files) {
            if !advice.edition.is_empty() {
                file["edition"] = Value::String(advice.edition);
            }
            file["warnings"] = json!(advice.warnings);
        }
        if let Some(position) = returned.keep {
            let id = files
                .get(position as usize)
                .and_then(|file| file["id"].as_str())
                .ok_or_else(malformed)?
                .to_owned();
            if group["kind"] == "exact" || returned.reason.is_empty() {
                return Err(malformed());
            }
            group["recommendation"] = json!({"id":id,"reason":returned.reason});
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../../tests/app/ingestion/files/organizer/tests.rs"]
mod tests;
