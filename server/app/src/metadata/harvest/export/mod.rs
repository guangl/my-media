use super::{CAST_FIELDS, CLIENT, DETAIL, query, string};
use crate::db::{self, Db, Result, invalid, offline};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use tokio::sync::Semaphore;
use zip::{ZipWriter, write::SimpleFileOptions};

mod assets;
mod media;
mod nfo;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Role {
    Actor,
    Voice,
    Director,
    Writer,
    Crew,
}
impl Role {
    fn code(self) -> &'static str {
        match self {
            Self::Actor => "actor",
            Self::Voice => "voice",
            Self::Director => "director",
            Self::Writer => "writer",
            Self::Crew => "crew",
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct OutputOptions {
    metadata: bool,
    raw: bool,
    nfo: bool,
    poster: bool,
    backdrop: bool,
    stills: bool,
    portraits: Vec<Role>,
    synopsis: bool,
    ratings: bool,
    credits: bool,
    episodes: bool,
    prefix: String,
    directory: String,
}
impl OutputOptions {
    pub(super) fn validate(&self) -> Result<()> {
        if self.directory.len() > 256 || self.prefix.len() > 256 || self.portraits.len() > 5 {
            return Err(invalid("请检查命名模板长度和头像类别"));
        }
        Ok(())
    }
}
#[derive(Serialize)]
struct OutputFile {
    path: String,
    kind: &'static str,
    person: Option<String>,
    url: String,
}

fn name(template: &str, record: &Value, id: &str) -> String {
    let title = ["title", "title_original", "title_ja", "title_en"]
        .into_iter()
        .find_map(|k| record["fields"][k].as_str())
        .unwrap_or(id);
    let year = string(&record["fields"]["release_date"])
        .chars()
        .take(4)
        .collect::<String>();
    let text = template
        .replace("${", "{")
        .replace("{title}", title)
        .replace("{series}", title)
        .replace("{id}", id)
        .replace("{year}", &year)
        .replace("{type}", &string(&record["media_type"]));
    text.chars()
        .filter(|c| c.is_alphanumeric() || " -_()（）".contains(*c))
        .take(64)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn put(zip: &mut ZipWriter<Cursor<Vec<u8>>>, path: String, data: &[u8]) -> Result<()> {
    zip.start_file(
        path,
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )
    .map_err(|_| invalid("压缩包文件名重复"))?;
    zip.write_all(data).map_err(|_| invalid("生成压缩包失败"))
}

static EXPORT: Semaphore = Semaphore::const_new(1);

pub(super) async fn save(pool: &Db, job: &Value) -> Result<String> {
    let _permit = EXPORT.acquire().await.map_err(offline)?;
    let options =
        json!({"ids":[job["id"]],"library":job["library"],"options":job["request"]["export"]});
    let bytes = build(pool, &options).await?;
    // Only server-generated identifiers enter the filesystem path.
    let path = format!("exports/{}.zip", string(&job["id"]));
    let destination = db::data().join(&path);
    tokio::task::spawn_blocking(move || {
        let directory = destination
            .parent()
            .ok_or_else(|| invalid("导出目录无效"))?;
        std::fs::create_dir_all(directory).map_err(offline)?;
        let mut temp = tempfile::NamedTempFile::new_in(directory).map_err(offline)?;
        temp.write_all(&bytes).map_err(offline)?;
        temp.persist(destination).map_err(offline)?;
        Ok::<_, connectrpc::ConnectError>(())
    })
    .await
    .map_err(offline)??;
    Ok(path)
}

pub(crate) async fn archive(pool: &Db, v: &Value) -> Result<Vec<u8>> {
    let _permit = EXPORT
        .try_acquire()
        .map_err(|_| invalid("另一个导出正在进行，请稍后再试"))?;
    build(pool, v).await
}

async fn build(pool: &Db, v: &Value) -> Result<Vec<u8>> {
    let options: OutputOptions =
        serde_json::from_value(v["options"].clone()).map_err(|_| invalid("请选择导出内容"))?;
    options.validate()?;
    let ids = v["ids"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 100)
        .ok_or_else(|| invalid("请选择 1 至 100 条记录"))?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut bytes = 0usize;
    let mut scheduled = HashSet::new();
    let mut originals = HashMap::<_, (String, usize, &'static str)>::new();
    for (index, id) in ids.iter().enumerate() {
        let mut record = query(pool, DETAIL, &json!({"id":id,"library":v["library"]})).await?;
        let key = string(record.get("work_id").unwrap_or(&record["query"]));
        let template = |s: &str| name(&s.replace("{row}", &(index + 1).to_string()), &record, &key);
        let dir = format!("{:03}-{}/", index + 1, template(&options.directory));
        let episode_names =
            options.prefix.contains("{episode") || options.prefix.contains("{season");
        let prefix = if episode_names {
            String::new()
        } else {
            template(&options.prefix)
        };
        let prefix = if prefix.is_empty() {
            prefix
        } else {
            format!("{prefix}-")
        };
        let mut files = Vec::new();
        let mut missed = Vec::new();
        let mut downloads = stream::iter(assets::selected_assets(&record, &options))
            .map(|a| {
                // buffered preserves order, so duplicates can copy the first ZIP entry.
                let first = scheduled.insert(a.url.clone());
                async move {
                    let result = if first {
                        assets::download(&CLIENT, &a).await
                    } else {
                        None
                    };
                    (a, result)
                }
            })
            .buffered(4);
        while let Some((asset, result)) = downloads.next().await {
            let original = originals.get(&asset.url);
            if let Some((len, ext)) = result
                .as_ref()
                .map(|(data, ext)| (data.len(), *ext))
                .or_else(|| original.map(|(_, len, ext)| (*len, *ext)))
            {
                bytes += len;
                if bytes > 128 * 1024 * 1024 {
                    return Err(invalid("导出超过 128 MiB，请分批下载"));
                }
                let path = format!("{prefix}{}-{:03}.{ext}", asset.kind, files.len() + 1);
                let target = format!("{dir}{path}");
                if let Some((source, _, _)) = original {
                    zip.deep_copy_file(source, &target)
                        .map_err(|_| invalid("复制导出图片失败"))?;
                } else if let Some((data, _)) = result {
                    put(&mut zip, target.clone(), &data)?;
                    originals.insert(asset.url.clone(), (target, len, ext));
                }
                files.push(OutputFile {
                    path,
                    kind: asset.kind,
                    person: asset.person,
                    url: asset.url.to_string(),
                });
            } else {
                missed.push(asset.url.to_string());
            }
        }
        let mut docs = vec![(
            "files.json",
            json!({"files":files,"failed":missed,"links":media::links(&record),"snapshot":id,"source_files":record["source_files"]}),
        )];

        if let Some(fields) = record["fields"].as_object_mut() {
            for (enabled, keys) in [
                (
                    options.synopsis,
                    &["description", "description_original", "tagline"][..],
                ),
                (options.credits, &CAST_FIELDS[..]),
                (
                    options.credits,
                    &[
                        "directors",
                        "writers",
                        "producers",
                        "voices",
                        "credits",
                        "crew",
                        "characters",
                    ][..],
                ),
                (
                    options.ratings,
                    &["rating", "imdb_rating", "critic_rating"][..],
                ),
                (options.episodes, &["episodes", "seasons"][..]),
            ] {
                if !enabled {
                    for k in keys {
                        fields.remove(*k);
                    }
                }
            }
        }
        if let Some(episodes) = record["fields"]["episodes"].as_array_mut() {
            for fields in episodes.iter_mut().filter_map(Value::as_object_mut) {
                if !options.synopsis {
                    fields.remove("description");
                    fields.remove("description_original");
                }
                if !options.ratings {
                    fields.remove("rating");
                }
                if !options.credits {
                    for key in CAST_FIELDS.into_iter().chain([
                        "crew",
                        "directors",
                        "writers",
                        "guest_stars",
                    ]) {
                        fields.remove(key);
                    }
                }
            }
        }
        if episode_names
            && options.metadata
            && let Some(episodes) = record["fields"]["episodes"].as_array()
        {
            for (i, ep) in episodes.iter().enumerate() {
                let Some(n) = ep["number"].as_u64() else {
                    continue;
                };
                let s = ep["season"].as_u64().unwrap_or(1);
                let pattern = options
                    .prefix
                    .replace("${", "{")
                    .replace("{seasonFormat}", &format!("{s:02}"))
                    .replace("{episodeFormat}", &format!("{n:02}"))
                    .replace("{season}", &s.to_string())
                    .replace("{episode}", &n.to_string())
                    .replace("{episodeTitle}", &string(&ep["title"]))
                    .replace("{row}", &(index + 1).to_string());
                let file = name(&pattern, &record, &key);
                let data = serde_json::to_vec_pretty(ep).map_err(|_| invalid("无法序列化分集"))?;
                bytes += data.len();
                if bytes > 128 * 1024 * 1024 {
                    return Err(invalid("导出超过 128 MiB，请分批下载"));
                }
                put(
                    &mut zip,
                    format!("{dir}episodes/{:03}/{file}-metadata.json", i + 1),
                    &data,
                )?;
            }
        }
        if options.nfo {
            let mut filenames = record["fields"]["episodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| {
                    Some(format!(
                        "S{:02}E{:02}.mkv",
                        e["season"].as_u64().unwrap_or(1),
                        e["number"].as_u64()?
                    ))
                })
                .collect::<Vec<_>>();
            if let Some(paths) = record["source_files"].as_array().filter(|p| !p.is_empty()) {
                filenames = paths.iter().map(string).collect();
            }
            for (path, xml) in nfo::documents(&record, &options, &filenames, &files) {
                bytes += xml.len();
                put(&mut zip, format!("{dir}{path}"), xml.as_bytes())?;
            }
        }
        if options.raw {
            docs.push(("sources.json", record["sources"].take()));
        }
        record.as_object_mut().unwrap().remove("sources");
        for key in ["localized_metadata", "localized_sources"] {
            if let Some(locales) = record[key].as_object_mut() {
                for fields in locales.values_mut().filter_map(Value::as_object_mut) {
                    fields.retain(|key, _| {
                        (options.episodes || !key.starts_with("episodes/"))
                            && (options.synopsis
                                || !(key.ends_with("description") || key == "tagline"))
                    });
                }
            }
        }
        if options.metadata {
            docs.push(("metadata.json", record));
        }
        for (path, data) in docs {
            let data = serde_json::to_vec_pretty(&data).map_err(|_| invalid("无法序列化"))?;
            bytes += data.len();
            if bytes > 128 * 1024 * 1024 {
                return Err(invalid("导出超过 128 MiB，请分批下载"));
            }
            put(&mut zip, format!("{dir}{prefix}{path}"), &data)?;
        }
    }
    zip.finish()
        .map(Cursor::into_inner)
        .map_err(|_| invalid("生成压缩包失败"))
}
