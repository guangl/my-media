use super::{db, string};
use crate::infrastructure::db::{Conn, ValueRow, offline};
use crate::infrastructure::db::{Db, Result, invalid, uuid};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::HashSet;

const MAX_FILES: usize = 30_000;

// An omitted selection means the filtered library. Never expand a malformed
// or empty explicit selection into a library-wide preview.
pub(super) fn selection(request: &Value) -> Result<Option<usize>> {
    let Some(targets) = request.get("targets") else {
        return Ok(None);
    };
    let targets = targets
        .as_array()
        .filter(|v| (1..=MAX_FILES).contains(&v.len()))
        .ok_or_else(|| invalid("请选择要预览的文件"))?;
    let mut ids = HashSet::new();
    for target in targets {
        let id = target["id"].as_str().unwrap_or_default();
        if !uuid(id)
            || !ids.insert(id.to_ascii_lowercase())
            || target["revision"]
                .as_str()
                .and_then(|s| s.parse::<i64>().ok())
                .is_none()
        {
            return Err(invalid("请核对所选文件和版本"));
        }
    }
    Ok(Some(targets.len()))
}

pub(super) async fn library(pool: &Db, request: &Value) -> Result<Value> {
    let expected = selection(request)?;
    let result = files(&mut *db::connection(pool).await?, request).await?;
    let count = result["count"].as_u64().unwrap_or_default() as usize;
    if count > MAX_FILES {
        return Err(invalid("超过 30,000 个文件，请在片库中缩小选择范围。"));
    }
    if expected.is_some_and(|size| size != count) {
        return Err(invalid("所选文件已变化或不可用，请刷新后重试"));
    }
    Ok(result)
}

pub(super) async fn files(c: &mut Conn, request: &Value) -> Result<Value> {
    let filter = metadata_providers::harvest::library_filter(request)
        .ok_or_else(|| invalid("请核对作品类型和筛选条件"))?;
    let preview = request["action"] == "previewLibrary";
    let targets = request["targets"].as_array().filter(|_| preview);
    let mut rows = Vec::new();
    let selected = targets.map_or(&[][..], Vec::as_slice);
    // A complete 30k selection exceeds PostgreSQL's parameter limit.
    for chunk in selected
        .chunks(5000)
        .chain(targets.is_none().then_some(&[][..]))
    {
        let selection = chunk
            .iter()
            .enumerate()
            .map(|(i, v)| json!([v["id"], v["revision"], i + 1]))
            .collect::<Vec<_>>();
        let args = [
            json!(string(&request["library"])),
            json!(filter.kinds),
            json!(targets.is_some()),
            json!(filter.summary),
            json!(filter.poster),
            json!(filter.episode),
            json!(filter.unmatched),
        ];
        let result = db::batch(
            include_str!("library.sql"),
            &args,
            &["uuid", "text", "integer"],
            &selection,
        )
        .map_err(offline)?
        .load::<ValueRow>(c)
        .await
        .map_err(offline)?;
        rows.extend(result);
    }
    Ok(metadata_providers::harvest::library_works(
        rows.into_iter().map(|r| r.data).collect(),
        preview,
        &string(&request["kind"]),
    ))
}
