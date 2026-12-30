//! Two-phase delivery. Record the output digest under the job lease before the
//! no-clobber write, then commit the language index without taking a metadata lease.
use super::{
    resolve,
    timing::{
        Inspector,
        arrival::{self, Outcome},
    },
};
use crate::{
    infrastructure::db,
    ingestion::files,
    ingestion::scanner,
    media::{captions, sidecars},
    subtitles::Task,
};
use diesel::{
    sql_query,
    sql_types::{Bool, Nullable, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use subtitle_core::Work;
use subtitle_core::language;
use subtitle_core::providers;

#[cfg(test)]
#[path = "../../../../tests/app/subtitles/process/publish/tests.rs"]
mod tests;

const BAD: &str = "无法写入独立外挂，请检查字幕目录的权限或文件冲突";
const DATABASE: &str = "更新字幕索引失败";
const CHANGED: &str = "文件、目标语言或核查状态变化，已停止写入";

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

async fn write(dir: &Path, target: &Path, content: &[u8], t: &Task) -> Work<()> {
    if dir.canonicalize().ok().as_deref() != Some(dir) || target.parent() != Some(dir) {
        return Err(BAD);
    }
    let mut staged = tempfile::NamedTempFile::new_in(dir).map_err(|_| BAD)?;
    staged.write_all(content).map_err(|_| BAD)?;
    staged.as_file().sync_all().map_err(|_| BAD)?;
    if !t.valid() || dir.canonicalize().ok().as_deref() != Some(dir) {
        return Err(CHANGED);
    }
    staged.persist_noclobber(target).map_err(|_| BAD)?;
    if fs::File::open(dir).and_then(|f| f.sync_all()).is_err() {
        if t.archive_guard().is_some() {
            retire(target, &digest(content)).await;
        }
        return Err(BAD);
    }
    Ok(())
}

fn previous(t: &Task, dir: &Path, current: &str) -> Option<(PathBuf, String)> {
    let old = t.generated.as_ref()?;
    let tag = old["tag"].as_str()?;
    let hash = old["digest"].as_str()?;
    if tag.is_empty() || tag == current || tag != language::tag(tag) || hash.len() != 64 {
        return None;
    }
    Some((dir.join(format!("mymedia.{tag}.srt")), hash.into()))
}

// Only retire an unmodified output we own, on rejection or after replacement.
// Never infer ownership from an extension, or remove manual/legacy sidecars.
async fn retire(path: &Path, hash: &str) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    if !meta.is_file()
        || !providers::local(path)
            .await
            .is_ok_and(|b| digest(&b) == hash)
    {
        return false;
    }
    files::retire_caption(path, &meta).is_ok()
}

async fn reserve(
    pool: &db::Db,
    t: &Task,
    hash: &str,
    rejected: &std::collections::BTreeMap<String, String>,
) -> Work<()> {
    let n = db::connection(pool)
        .await
        .map_err(|_| DATABASE)?
        .transaction::<_, diesel::result::Error, _>(async |c| {
            let n = sql_query(db::subtitle_filters::render(include_str!("reserve.sql")))
                .bind::<Text, _>(&t.lease)
                .bind::<Text, _>(hash)
                .bind::<Text, _>(&t.path)
                .bind::<Text, _>(&t.language)
                .bind::<Nullable<Text>, _>(t.timing_source.as_deref())
                .bind::<Text, _>(&t.item_id)
                .bind::<Nullable<Text>, _>(t.archive_guard())
                .execute(c)
                .await?;
            if n == 1 {
                sql_query("DELETE FROM mymedia.reserved_rejection WHERE item_id=$1::uuid")
                    .bind::<Text, _>(&t.item_id)
                    .execute(c)
                    .await?;
                let rows = rejected
                    .iter()
                    .enumerate()
                    .map(|(i, (source, reason))| json!([t.item_id, i + 1, source, reason]))
                    .collect::<Vec<_>>();
                db::insert(
                    c,
                    "INSERT INTO mymedia.reserved_rejection(item_id,position,source,reason)",
                    &["uuid", "integer", "text", "text"],
                    &rows,
                )
                .await?;
            }
            Ok(n)
        })
        .await
        .map_err(|_| DATABASE)?;
    if n != 1 || !t.valid() {
        if t.archive_guard().is_some() {
            t.stage(pool, "重新核对档案字幕身份").await?;
        }
        return Err(CHANGED);
    }
    Ok(())
}

async fn record(pool: &db::Db, t: &Task, hash: &str, tag: &str, only_sidecar: bool) -> Work<bool> {
    let n=db::connection(pool).await.map_err(|_|DATABASE)?.transaction::<_,diesel::result::Error,_>(async |c|{
    let n = sql_query(db::subtitle_filters::render(include_str!("record.sql")))
        .bind::<Text, _>(&t.lease)
        .bind::<Text, _>(&t.path)
        .bind::<Text, _>(&t.language)
        .bind::<Text, _>(hash)
        .bind::<Text, _>(tag)
        .bind::<Bool, _>(language::chinese(&t.language))
        .bind::<Nullable<Text>, _>(t.timing_source.as_deref())
        .bind::<Text, _>(&t.item_id)
        .bind::<Bool, _>(only_sidecar)
        .bind::<Nullable<Text>, _>(t.archive_guard())
        .execute(c).await?;
        if n==1{
            sql_query("DELETE FROM mymedia.subtitle_rejected_source WHERE item_id=$1::uuid")
                .bind::<Text,_>(&t.item_id).execute(c).await?;
            sql_query("INSERT INTO mymedia.subtitle_rejected_source(item_id,source,reason)
                SELECT item_id,source,reason FROM mymedia.reserved_rejection WHERE item_id=$1::uuid")
                .bind::<Text,_>(&t.item_id).execute(c).await?;
        }
        Ok(n)
    }).await.map_err(|_|DATABASE)?;
    Ok(n == 1)
}

async fn stale_reservation(pool: &db::Db, t: &Task, hash: &str) -> Work<bool> {
    let Some(identity) = t.archive_guard() else {
        return Ok(false);
    };
    let rows = sql_query(db::subtitle_filters::render(include_str!("stale.sql")))
        .bind::<Text, _>(&t.item_id)
        .bind::<Text, _>(&t.lease)
        .bind::<Text, _>(hash)
        .bind::<Text, _>(identity)
        .bind::<Text, _>(&t.path)
        .bind::<Text, _>(&t.language)
        .load::<db::TextRow>(&mut *db::connection(pool).await.map_err(|_| DATABASE)?)
        .await
        .map_err(|_| DATABASE)?;
    Ok(!rows.is_empty())
}

pub(super) fn output_path(t: &Task, dir: &Path, tag: &str) -> Work<PathBuf> {
    let target = dir.join(format!("mymedia.{tag}.srt"));
    // Title-based reservations only ever write under the managed file ID.
    // A byte-identical legacy sidecar is not ours to recover or retire.
    if tag == "zh" && t.reserved_identity.is_none() {
        let legacy = Path::new(&t.path).with_extension("mymedia.zh.srt");
        if legacy.symlink_metadata().is_ok() && !target.try_exists().map_err(|_| BAD)? {
            return Ok(legacy);
        }
    }
    Ok(target)
}

// The index transaction may have committed even if the worker never reached
// finish. Do not overwrite its rejected-source list or repeat publication.
pub(super) fn indexed(t: &Task, tag: &str, hash: &str) -> bool {
    t.covered
        && t.generated.as_ref().is_some_and(|old| {
            old["tag"] == tag
                && old["digest"] == hash
                && old["timingSource"].as_str() == t.timing_source.as_deref()
        })
}

pub(super) async fn save(pool: &db::Db, t: &Task) -> Work<String> {
    let tag = language::tag(&t.language);
    if tag.is_empty() {
        return Err("媒体库语言暂不支持字幕处理");
    }
    let root = captions::managed_root(true).ok_or(BAD)?;
    let dir = captions::managed_dir(&root, &t.file_id, true).ok_or(BAD)?;
    let target = output_path(t, &dir, tag)?;
    let recovered = target.symlink_metadata().is_ok();
    let mut inspector = Inspector::default();
    let (hash, mut message) = if recovered {
        let hash = t.digest.as_deref().ok_or("已存在独立外挂，不会覆盖")?;
        if digest(&providers::local(&target).await?) != hash {
            return Err("外挂文件已被替换，请人工核实");
        }
        // Reuse the identity only if this is the exact reserved file. When a
        // crash preceded the write, a new source must be allowed to win.
        if let Some(key) = &t.reserved_identity {
            t.archive_guard.set(key.clone()).map_err(|_| CHANGED)?;
        }
        (hash.to_owned(), "恢复已写入的字幕".to_owned())
    } else {
        let (content, message) = if let Some(source) = t.timing_source.as_deref() {
            t.stage(pool, "核对随片字幕与原声音轨").await?;
            let outcome = arrival::inspect(t, source, &mut inspector).await?;
            t.stage(pool, "复查随片字幕及文件版本").await?;
            match outcome {
                Outcome::Keep(detail) => return Ok(detail.into()),
                Outcome::Correct(content, detail) => (content, detail),
                Outcome::Replace(receipt) => {
                    t.stage(pool, "随片字幕未通过验收，查找其他来源").await?;
                    let (content, detail) = resolve::produce(pool, t, &mut inspector).await?;
                    receipt.verify(t).await?;
                    (content, format!("已保留原件并验收替代字幕 · {detail}"))
                }
            }
        } else {
            resolve::produce(pool, t, &mut inspector).await?
        };
        let hash = digest(content.as_bytes());
        reserve(pool, t, &hash, inspector.rejected_sources()).await?;
        write(&dir, &target, content.as_bytes(), t).await?;
        (hash, message)
    };
    let visible = sidecars::available(&t.path, &t.file_id, true).await;
    if !t.valid() || !visible.contains(&target) {
        if !recovered && t.archive_guard().is_some() && retire(&target, &hash).await {
            t.stage(pool, "重新核对档案字幕身份").await?;
            return Err(CHANGED);
        }
        return Err("外挂已保存，未能匹配本片，请人工复核");
    }
    if !(recovered && indexed(t, tag, &hash))
        && !record(pool, t, &hash, tag, visible.len() == 1).await?
    {
        let ours = !recovered || stale_reservation(pool, t, &hash).await?;
        let retired = ours && retire(&target, &hash).await;
        if retired && t.archive_guard().is_some() {
            t.stage(pool, "重新核对档案字幕身份").await?;
        }
        return Err(CHANGED);
    }
    if let Some(source) = t.timing_source.as_deref() {
        scanner::retire_timing_import(&t.file_id, &t.path, &t.version, &t.language, source, &hash)
            .await;
    }
    if let Some((old, old_hash)) = previous(t, &dir, tag)
        && old.symlink_metadata().is_ok()
        && !retire(&old, &old_hash).await
    {
        message.push_str(" · 旧外挂已变动，保留原件");
    }
    Ok(message)
}
