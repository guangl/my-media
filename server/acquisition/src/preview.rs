//! Offline inventory import. Only the preview evaluator can inspect the feeds.
use crate::{Acquisition, compat::Startup, config, entries, rows, s};
use media_organizer_core::intake::Work;
use serde_json::{Value, json};
use std::{ffi::OsString, fs, io::Read, path::Path};
use tempfile::NamedTempFile;

#[cfg(test)]
#[path = "../tests/unit/preview/tests.rs"]
mod tests;

fn files(root: &Path, show: &Value) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    let dir = Work {
        kind: "anime",
        title: s(&show["title"]),
        season: crate::num(&show["season"]) as u32,
    }
    .folder(root)
    .map_err(std::io::Error::other)?;
    if !dir.exists() {
        return Ok(names);
    }
    if dir.canonicalize()? != dir {
        return Err(std::io::Error::other("拒绝通过符号链接读取库存"));
    }
    for item in dir.read_dir()? {
        let item = item?;
        if item.file_type()?.is_file() && item.metadata()?.len() > 0 {
            names.push(item.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

pub(super) fn build(args: &[OsString], input: &mut dyn Read) -> Startup {
    let output = std::path::absolute(config("STATE").unwrap_or("demo/acceptance.json".into()))?;
    if output.try_exists()? {
        return Err("验收副本已存在".into());
    }
    let (shows, mut inventory, root) = match args {
        [] | [_] => {
            let (shows, inventory): (Vec<Value>, Value) = if let [file] = args {
                serde_json::from_slice(&fs::read(file)?)?
            } else {
                serde_json::from_reader(input)?
            };
            if !inventory.is_object() {
                return Err("库存格式无效".into());
            }
            (shows, inventory, None)
        }
        [file, library] => (
            serde_json::from_slice(&fs::read(file)?)?,
            json!({}),
            Some(fs::canonicalize(library)?),
        ),
        _ => return Err("用法：preview [备份与库存.json] 或 preview 备份.json 媒体目录".into()),
    };
    let dir = tempfile::tempdir()?;
    let (app, _) = Acquisition::open(dir.path().join("preview.json"), String::new(), true, false)?;
    app.command("import", &json!({"rows":shows}))?;
    let mut state = app.read();
    for (_, show) in entries(&state["shows"]) {
        if show["kind"] != "anime" {
            return Err("仅支持番剧验收副本".into());
        }
        if let Some(root) = &root
            && show["enabled"] == true
        {
            let key = format!("{}/{}", s(&show["title"]), show["season"]);
            inventory[key] = json!(files(root, show)?);
        }
    }
    state["inventory"] = inventory;
    app.commit(&state)?;
    app.command("refresh", &json!({}))?;
    let result = app.read();
    for (_, info) in entries(&result["status"]) {
        println!(
            "已入库 {} 集，候选 {} 集，来源错误 {} 条",
            rows(&info["have"]).len(),
            rows(&info["gaps"]).len(),
            rows(&info["errors"]).len()
        );
    }
    let parent = output.parent().ok_or("验收路径无效")?;
    fs::create_dir_all(parent)?;
    let mut file = NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, &result)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(output)?;
    Ok(())
}
