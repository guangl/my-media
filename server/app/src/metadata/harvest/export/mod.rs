use super::{DETAIL, query, string};
use crate::{
    infrastructure::db::{self, Db, Result, invalid, offline},
    metadata::endpoint,
};
use futures_util::{StreamExt, stream};
use metadata_core::{
    OutputFile, OutputOptions,
    export::{Names, source_names},
    media, nfo,
};
use metadata_providers::assets;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Seek, Write};
use tempfile::NamedTempFile;
use tokio::sync::Semaphore;
use zip::{ZipWriter, write::SimpleFileOptions};

fn put(zip: &mut ZipWriter<NamedTempFile>, path: String, data: &[u8]) -> Result<()> {
    zip.start_file(
        path,
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )
    .map_err(|_| invalid("压缩包文件名重复"))?;
    zip.write_all(data).map_err(|_| invalid("生成压缩包失败"))
}

static EXPORT: Semaphore = Semaphore::const_new(1);

pub(super) async fn save(pool: &Db, job: &Value) -> Result<Option<String>> {
    let permit = EXPORT.acquire().await.map_err(offline)?;
    let options =
        json!({"ids":[job["id"]],"library":job["library"],"options":job["request"]["export"]});
    let path = format!("exports/{}.zip", string(&job["id"]));
    let destination = db::data().join(&path);
    let pool = pool.clone();
    let runtime = tokio::runtime::Handle::current();
    let result = tokio::task::spawn_blocking(move || {
        let directory = destination
            .parent()
            .ok_or_else(|| invalid("导出目录无效"))?;
        std::fs::create_dir_all(directory).map_err(offline)?;
        let file = NamedTempFile::new_in(directory).map_err(offline)?;
        runtime
            .block_on(build(&pool, &options, file, true))
            .map(|file| file.map(|file| (file, destination, permit)))
    })
    .await
    .map_err(offline)??;
    let Some((file, destination, _permit)) = result else {
        return Ok(None);
    };
    // Dropping a timed-out task does not stop spawn_blocking. Only the live caller may publish.
    file.persist(destination).map_err(offline)?;
    Ok(Some(path))
}

pub(crate) async fn archive(pool: &Db, v: Value) -> Result<std::fs::File> {
    let permit = EXPORT
        .try_acquire()
        .map_err(|_| invalid("另一个导出正在进行，请稍后再试"))?;
    let pool = pool.clone();
    let runtime = tokio::runtime::Handle::current();
    // ZIP writes and read-back for repeated artwork must not block the async workers.
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let file = NamedTempFile::new().map_err(offline)?;
        let mut output = runtime
            .block_on(build(&pool, &v, file, false))?
            .ok_or_else(|| invalid("元数据服务暂不可用"))?
            .into_file();
        output.rewind().map_err(offline)?;
        Ok(output)
    })
    .await
    .map_err(offline)?
}

async fn build(
    pool: &Db,
    v: &Value,
    file: NamedTempFile,
    automatic: bool,
) -> Result<Option<NamedTempFile>> {
    let options: OutputOptions =
        serde_json::from_value(v["options"].clone()).map_err(|_| invalid("请选择导出内容"))?;
    options.validate().map_err(invalid)?;
    let ids = v["ids"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 100)
        .ok_or_else(|| invalid("请选择 1 至 100 条记录"))?;
    let remote = endpoint().ok();
    let endpoint = remote.as_ref();
    let mut zip = ZipWriter::new(file);
    let mut bytes = 0usize;
    let mut scheduled = HashSet::new();
    let mut originals = HashMap::<_, (String, usize, &'static str)>::new();
    for (index, id) in ids.iter().enumerate() {
        let mut record = query(pool, DETAIL, &json!({"id":id,"library":v["library"]})).await?;
        let names = Names::new(&options, &record, index);
        let dir = &names.directory;
        let prefix = &names.prefix;
        let mut files = Vec::new();
        let mut missed = Vec::new();
        let mut downloads = stream::iter(assets::selected_assets(&record, &v["options"]))
            .map(|a| {
                // buffered preserves order, so duplicates can copy the first ZIP entry.
                let first = scheduled.insert(a.url.clone());
                async move {
                    let result = match (first, endpoint) {
                        (false, _) => Ok(None),
                        (true, Some(peer)) => a.download_from(peer).await,
                        (true, None) => Err("未配置元数据服务".to_owned()),
                    };
                    (a, result)
                }
            })
            .buffered(4);
        while let Some((asset, result)) = downloads.next().await {
            let result = match result {
                Ok(image) => image,
                Err(_) if automatic => return Ok(None),
                Err(_) => None,
            };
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

        options.select_fields(&mut record);
        for (path, ep) in names.episodes(&options, &record) {
            let data = serde_json::to_vec_pretty(ep).map_err(|_| invalid("无法序列化分集"))?;
            bytes += data.len();
            if bytes > 128 * 1024 * 1024 {
                return Err(invalid("导出超过 128 MiB，请分批下载"));
            }
            put(&mut zip, format!("{dir}{path}"), &data)?;
        }
        if options.nfo {
            let filenames = source_names(&record);
            for (path, xml) in nfo::documents(&record, &options, &filenames, &files) {
                bytes += xml.len();
                put(&mut zip, format!("{dir}{path}"), xml.as_bytes())?;
            }
        }
        if options.raw {
            docs.push(("sources.json", record["sources"].take()));
        }
        options.select_locales(&mut record);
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
        .map(Some)
        .map_err(|_| invalid("生成压缩包失败"))
}
