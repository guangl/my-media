use super::{Lease, captions, same, version};
use crate::{
    db::{self, Result, invalid, offline},
    files, playback, services,
    viewing::Data,
};
use diesel::{
    sql_query,
    sql_types::{Array, Text},
};
use diesel_async::RunQueryDsl;
use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use regex::Regex;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub(crate) fn simplified(text: &str, ass: bool) -> String {
    static CC: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::T2s).expect("embedded T2S"));
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^}]*\}|<[^>]*>").unwrap());
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut start = 0;
        if ass {
            let Some((offset, _)) = line.match_indices(',').nth(8).filter(|_| {
                line.get(..9)
                    .is_some_and(|s| s.eq_ignore_ascii_case("Dialogue:"))
            }) else {
                out.push_str(line);
                continue;
            };
            start = offset + 1;
            out.push_str(&line[..start]);
        }
        while let Some(tag) = TAG.find_at(line, start) {
            out.push_str(&CC.convert(&line[start..tag.start()]));
            out.push_str(tag.as_str());
            start = tag.end();
        }
        out.push_str(&CC.convert(&line[start..]));
    }
    out
}
fn conflict() -> connectrpc::ConnectError {
    invalid("字幕源或目标已变化，保留原文件")
}
fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or_else(conflict)?;
    if parent.canonicalize().map_err(offline)? != parent {
        return Err(conflict());
    }
    if path.symlink_metadata().is_err() {
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(offline)?;
        tmp.write_all(bytes).map_err(offline)?;
        tmp.as_file().sync_all().map_err(offline)?;
        tmp.persist_noclobber(path).map_err(offline)?;
        fs::File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(offline)?;
    }
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
        || fs::read(path).map_err(offline)? != bytes
    {
        return Err(conflict());
    }
    Ok(())
}
fn import(video: &str, fp: &str, id: &str, path: &Path, suffix: &str) -> Result<bool> {
    let meta = path.symlink_metadata().map_err(offline)?;
    if !meta.is_file()
        || path.canonicalize().map_err(offline)? != path
        || !same(video, fp)
        || playback::live::in_use(Path::new(video))
    {
        return Ok(false);
    }
    if meta
        .modified()
        .map_err(offline)?
        .elapsed()
        .is_ok_and(|age| age.as_secs() < 45)
    {
        return Ok(true);
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .ok_or_else(conflict)?
        .to_ascii_lowercase();
    let limit = if ext == "sup" { 128 << 20 } else { 8 << 20 };
    if !(1..=limit).contains(&meta.len()) {
        return Ok(false);
    }
    let mut source = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(offline)?;
    if version(&source.metadata().map_err(offline)?) != version(&meta) {
        return Err(conflict());
    }
    let mut bytes = Vec::new();
    (&mut source)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(offline)?;
    if bytes.len() as u64 != meta.len() {
        return Err(conflict());
    }
    let language = captions::chinese(suffix);
    if language == "unknown" {
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return Ok(false);
        };
        if ext == "sup"
            || text.chars().any(|ch| ('ぁ'..='ヿ').contains(&ch))
            || text
                .chars()
                .filter(|ch| ('一'..='鿿').contains(ch))
                .take(20)
                .count()
                < 20
        {
            return Ok(false);
        }
    }
    let name = path.file_name().ok_or_else(conflict)?;
    let base = db::data().canonicalize().map_err(offline)?;
    let archive = captions::directory(base.join("shared"), true)
        .and_then(|p| captions::directory(p.join("subtitles"), true))
        .and_then(|p| captions::directory(p.join("original"), true))
        .and_then(|p| captions::managed_dir(&p, id, true))
        .ok_or_else(conflict)?;
    publish(&archive.join(name), &bytes)?;
    if language != "no" {
        let dir = captions::managed_root(true)
            .and_then(|p| captions::managed_dir(&p, id, true))
            .ok_or_else(conflict)?;
        if ext == "sup" {
            if !["zh-cn", "zh-hans", "chs", "sc", "简体", "简中"]
                .contains(&suffix.to_lowercase().trim_end_matches(".sup"))
            {
                return Ok(false);
            }
            publish(&dir.join(name), &bytes)?;
        } else {
            let text = std::str::from_utf8(&bytes).map_err(offline)?;
            if !text.chars().any(|ch| ('一'..='鿿').contains(&ch)) {
                return Ok(false);
            }
            let converted = simplified(text, matches!(ext.as_str(), "ass" | "ssa"));
            let digest = blake3::hash(converted.as_bytes()).to_hex();
            publish(
                &dir.join(format!("import-{}.zh-Hans.{ext}", &digest[..16])),
                converted.as_bytes(),
            )?;
        }
    }
    if !same(video, fp) || version(&source.metadata().map_err(offline)?) != version(&meta) {
        return Err(conflict());
    }
    files::retire_caption(path, &meta)?;
    Ok(false)
}

pub(super) async fn collect(
    pool: &db::Db,
    l: &Lease,
    root: &str,
    entries: Vec<(String, PathBuf, String)>,
) -> Result<bool> {
    let protected = services::torrents(pool, "all").await?;
    let paths: Vec<_> = entries.iter().map(|e| &e.0).collect();
    let rows = sql_query(
        "SELECT json_build_array(c.path,c.fingerprint,f.id)::text data FROM mymedia.catalog c
 JOIN mymedia.library l ON l.id=c.library_id JOIN mymedia.edition e ON e.media_id=c.id
 JOIN mymedia.media_file f ON f.edition_id=e.id AND f.path=c.path
 JOIN mymedia.scan s ON s.library_id=l.id
 WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
 AND c.root=$3 AND c.path=ANY($4) AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
 AND NOT l.retired AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''",
    )
    .bind::<Text, _>(&l.id)
    .bind::<Text, _>(&l.token)
    .bind::<Text, _>(root)
    .bind::<Array<Text>, _>(paths)
    .load::<Data>(&mut db::connection(pool).await?)
    .await
    .map_err(offline)?;
    let mut known = HashMap::new();
    for row in rows {
        let (path, fp, id): (String, String, String) =
            serde_json::from_str(&row.data).map_err(offline)?;
        known.insert(path, (fp, id));
    }
    tokio::task::spawn_blocking(move || {
        let mut retry = false;
        for (video, path, suffix) in entries {
            let Some((fp, id)) = known.get(&video) else {
                continue;
            };
            if protected
                .iter()
                .any(|p| path.starts_with(p) || Path::new(&video).starts_with(p))
            {
                continue;
            }
            match import(&video, fp, id, &path, &suffix) {
                Ok(again) => retry |= again,
                Err(_) => tracing::warn!(file_id=%id,"subtitle import failed, source retained"),
            }
        }
        retry
    })
    .await
    .map_err(offline)
}
