//! Rebuildable portable metadata. PostgreSQL remains authoritative.
use crate::{infrastructure::db, infrastructure::db::Database, infrastructure::db::ValueRow};
use blake3::Hasher;
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use metadata_providers::artwork::tmdb_parts;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, DirBuilder, File},
    io::{self, Write},
    os::unix::fs::DirBuilderExt,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use tokio::{sync::Notify, time::sleep};

#[cfg(test)]
#[path = "../../../../tests/app/library/storage/tests.rs"]
mod tests;

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn directory(base: &Path, relative: &str) -> io::Result<PathBuf> {
    let mut dir = base.to_owned();
    for part in Path::new(relative).components() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        dir.push(name);
        if let Err(err) = DirBuilder::new().mode(0o700).create(&dir)
            && err.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(err);
        }
        if !dir.symlink_metadata()?.is_dir() {
            return Err(invalid());
        }
    }
    Ok(dir)
}

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => fs::read(path).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        _ => Err(invalid()),
    }
}

fn save(path: &Path, value: &Value) -> io::Result<()> {
    let data = serde_json::to_vec_pretty(value)?;
    if read(path)?.as_deref() == Some(&data) {
        return Ok(());
    }
    let parent = path.parent().ok_or_else(invalid)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(&data)?;
    // File and episode records are rebuildable. Keep allocation manifests durable.
    let durable = matches!(
        path.file_name().and_then(|v| v.to_str()),
        Some("library.json" | "layout.json")
    );
    if durable {
        temp.as_file().sync_all()?;
    }
    temp.persist(path)?;
    if durable {
        File::open(parent)?.sync_all()?;
    }
    Ok(())
}

// Stream large bitmap subtitles without keeping two complete files in memory.
fn copy_asset(src: &Path, dest: &Path) -> io::Result<()> {
    let meta = src.symlink_metadata()?;
    if !meta.is_file() {
        return Err(invalid());
    }
    match dest.symlink_metadata() {
        Ok(m) if !m.is_file() => return Err(invalid()),
        Ok(m) if m.len() == meta.len() => {
            let digest = |p: &Path| -> io::Result<_> {
                Ok(Hasher::new().update_reader(File::open(p)?)?.finalize())
            };
            if digest(src)? == digest(dest)? {
                return Ok(());
            }
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut temp = NamedTempFile::new_in(dest.parent().ok_or_else(invalid)?)?;
    if io::copy(&mut File::open(src)?, &mut temp)? != meta.len()
        || src.symlink_metadata()?.modified()? != meta.modified()?
    {
        return Err(invalid());
    }
    temp.persist(dest)?;
    Ok(())
}

pub(crate) fn prepare(base: &Path) -> io::Result<()> {
    for area in [
        "config",
        "cache",
        "shared/subtitles/active",
        "shared/subtitles/original",
        "shared/images/catalog",
        "shared/metadata/posters",
        "indexes",
        "runtime",
        "migrations",
        "exports",
        "libraries",
    ] {
        directory(base, area)?;
    }
    let path = base.join("layout.json");
    if let Some(bytes) = read(&path)? {
        let old: Value = serde_json::from_slice(&bytes)?;
        if old["version"] != 1 {
            return Err(invalid());
        }
        return Ok(());
    }
    save(&path, &json!({"version":1,"manifestVersion":1}))
}

fn id(v: &Value) -> io::Result<&str> {
    v.as_str()
        .filter(|s| crate::infrastructure::db::uuid(s))
        .ok_or_else(invalid)
}
fn number(v: &Value) -> Option<String> {
    v.as_str()?.parse::<u32>().ok().map(|n| format!("{n:02}"))
}

// Assets live outside the served image tree. Never follow links out of the data volume.
fn assets(base: &Path, work: &Path, dir: &Path, item: &Value) -> io::Result<Vec<String>> {
    let mut refs = vec![];
    for target in ["active", "original"] {
        let folder = base
            .join("shared/subtitles")
            .join(target)
            .join(id(&item["file"]["id"])?);
        match folder.canonicalize() {
            Ok(p) if p == folder => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            _ => return Err(invalid()),
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry.file_name().into_string().map_err(|_| invalid())?;
            let sub = format!("subtitles/{target}");
            let out = directory(dir, &sub)?.join(&name);
            copy_asset(&entry.path(), &out)?;
            refs.push(format!("files/{}/{sub}/{name}", id(&item["file"]["id"])?));
        }
    }
    let fields = &item["fields"];
    for value in [
        &item["thumbnail"],
        &fields["poster"],
        &fields["backdrop"],
        &fields["seasonPoster"],
        &fields["landscape"],
        &fields["logo"],
        &fields["still"],
        &fields["gallery"],
    ] {
        for url in value.as_str().unwrap_or_default().lines() {
            let src = if let Some(name) = url
                .strip_prefix("/images/catalog/")
                .filter(|n| n.ends_with(".webp") && !n.contains('/'))
            {
                format!("images/catalog/{name}")
            } else if let Some((digest, _)) = url
                .strip_prefix("/images/posters/")
                .and_then(|s| s.split_once('-'))
                .filter(|(s, _)| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                format!("metadata/posters/{digest}")
            } else if let Some((size, name)) = tmdb_parts(url) {
                format!("metadata/tmdb/{size}/{name}")
            } else {
                continue;
            };
            let path = base.join("shared").join(&src);
            if path.canonicalize().is_ok_and(|p| p == path) {
                let rel = format!("artwork/{src}");
                let dest = directory(work, rel.rsplit_once('/').unwrap().0)?;
                copy_asset(&path, &dest.join(path.file_name().unwrap()))?;
                refs.push(rel);
            }
        }
    }
    refs.sort();
    refs.dedup();
    Ok(refs)
}

fn library(base: &Path, mut lib: Value, rows: Vec<ValueRow>) -> io::Result<()> {
    let dir = directory(base, &format!("libraries/{}", id(&lib["id"])?))?;
    let manifest = dir.join("library.json");
    let old: Value = serde_json::from_slice(&read(&manifest)?.unwrap_or_else(|| b"{}".to_vec()))?;
    let mut groups = BTreeMap::<String, Vec<Value>>::new();
    for row in rows {
        let mut item: Value = row.data;
        let key = item
            .as_object_mut()
            .ok_or_else(invalid)?
            .remove("identity")
            .ok_or_else(invalid)?;
        groups
            .entry(key.as_str().ok_or_else(invalid)?.into())
            .or_default()
            .push(item);
    }
    // When a work splits, reserve its old ID for the group containing that item.
    let mut groups = groups.into_values().collect::<Vec<_>>();
    groups.sort_by_key(|items| {
        !items
            .iter()
            .any(|item| item["id"] == old["works"][item["id"].as_str().unwrap_or_default()])
    });
    let mut used = HashSet::new();
    let mut assignments = BTreeMap::new();
    for items in groups {
        // Retain the allocation on title correction, file replacement or a new episode.
        let ids = items
            .iter()
            .map(|v| id(&v["id"]))
            .collect::<io::Result<Vec<_>>>()?;
        let key = ids
            .iter()
            .filter_map(|i| id(&old["works"][*i]).ok())
            .chain(ids.iter().copied())
            .find(|s| used.insert(s.to_string()))
            .ok_or_else(invalid)?
            .to_owned();
        for i in ids {
            assignments.insert(i.to_owned(), key.clone());
        }
        let work = directory(&dir, &format!("works/{key}"))?;
        let mut seasons = BTreeMap::<String, BTreeMap<String, Vec<String>>>::new();
        let mut records = vec![];
        for mut item in items {
            let file_id = id(&item["file"]["id"])?.to_owned();
            let file = directory(&work, &format!("files/{file_id}"))?;
            let refs = assets(base, &work, &file, &item)?;
            let mut info = item["file"].take();
            info["assets"] = json!(refs);
            save(&file.join("file.json"), &info)?;
            item["file"] = json!(file_id);
            if let (Some(s), Some(e)) = (number(&item["season"]), number(&item["episode"])) {
                seasons
                    .entry(s)
                    .or_default()
                    .entry(e)
                    .or_default()
                    .push(file_id);
            }
            records.push(item);
        }
        for (s, episodes) in seasons {
            let season = directory(&work, &format!("seasons/{s}"))?;
            let folder = directory(&season, "episodes")?;
            for (e, files) in &episodes {
                save(
                    &folder.join(format!("{e}.json")),
                    &json!({"episode":e,"files":files}),
                )?;
            }
            save(
                &season.join("season.json"),
                &json!({"season":s,"episodes":episodes.keys().collect::<Vec<_>>()}),
            )?;
        }
        save(&work.join("work.json"), &json!({"id":key,"items":records}))?;
    }
    lib["works"] = json!(assignments);
    save(&manifest, &lib)
}

pub(crate) async fn sync(pool: &db::Db) -> db::Result<()> {
    refresh(pool, &mut BTreeMap::new()).await
}

async fn refresh(pool: &db::Db, seen: &mut BTreeMap<String, (Value, Instant)>) -> db::Result<()> {
    let base = db::data().canonicalize().map_err(db::offline)?;
    let lock = File::options()
        .create(true)
        .append(true)
        .open(base.join("runtime/layout.lock"))
        .map_err(db::offline)?;
    lock.try_lock().map_err(db::offline)?;
    let libs = sql_query(include_str!("library.sql"))
        .load::<ValueRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(db::offline)?;
    for row in libs {
        crate::infrastructure::resources::yield_to_playback().await;
        let mut lib: Value = row.data.clone();
        let key = id(&lib["id"]).map_err(db::offline)?.to_owned();
        // Sidecars and artwork can change independently of the catalog revision.
        if seen.get(&key).is_some_and(|(prev, when)| {
            prev == &row.data && when.elapsed() < Duration::from_secs(3600)
        }) {
            continue;
        }
        lib.as_object_mut().unwrap().remove("change");
        let rows=db::connection(pool).await?.build_transaction().read_only().repeatable_read()
            .run::<_,diesel::result::Error,_>(async |c| {
                let mut rows = sql_query(crate::infrastructure::db::projection::render(include_str!("items.sql")))
                    .bind::<Text, _>(&key).load::<ValueRow>(c).await?;
                db::catalog::load(c,&mut rows).await?;
                db::probe::load(c,&mut rows).await?;
                let units=sql_query("SELECT t.item_id,t.position,t.title,t.section AS \"group\",t.line,t.start_ms AS \"startMs\"
                    FROM mymedia.catalog_content t JOIN mymedia.catalog_item c ON c.id=t.item_id
                    WHERE c.library_id=$1::uuid AND NOT c.removed ORDER BY t.item_id,t.position")
                    .bind::<Text,_>(&key).load::<ValueRow>(c).await?;
                let mut contents:BTreeMap<String,Vec<Value>>=BTreeMap::new();
                let units=db::catalog::properties_for(c,"content_property",units).await?;
                for unit in units{
                    let id=unit.data["item_id"].as_str().unwrap().to_owned();
                    contents.entry(id).or_default().push(unit.content());
                }
                for row in &mut rows{
                    let info=row.media_info();
                    let data=row.data.as_object_mut().unwrap();
                    let id=data["id"].as_str().unwrap().to_owned();
                    let mut file=json!({"id":data.remove("file_id"),"item":id,"mediaInfo":info,"contents":contents.get(&id).map_or(&[][..],Vec::as_slice)});
                    for key in ["edition","root","path","fingerprint","bytes","digest"]{
                        file[key]=data.remove(key).unwrap();
                    }
                    row.data["file"]=file;
                }
                Ok(rows)
            }).await.map_err(db::offline)?;
        let root = base.clone();
        tokio::task::spawn_blocking(move || library(&root, lib, rows))
            .await
            .map_err(db::offline)?
            .map_err(db::offline)?;
        seen.insert(key, (row.data, Instant::now()));
    }
    Ok(())
}
static CHANGED: Notify = Notify::const_new();

pub(crate) fn changed() {
    CHANGED.notify_one();
}

pub(crate) async fn monitor(database: Arc<Database>) {
    sleep(Duration::from_secs(5)).await;
    let mut seen = BTreeMap::new();
    loop {
        if let Ok(pool) = database.ready().await
            && refresh(pool, &mut seen).await.is_err()
        {
            tracing::warn!("资料目录同步未完成，稍后重试");
        }
        tokio::select! {
            _ = sleep(Duration::from_secs(60)) => (),
            _ = CHANGED.notified() => sleep(Duration::from_secs(3)).await,
        }
    }
}
