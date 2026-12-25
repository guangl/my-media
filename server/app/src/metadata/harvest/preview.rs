use super::query;
use crate::db::{Db, Result, invalid, uuid};
use serde_json::Value;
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
    if !matches!(request["kind"].as_str(), Some("movie" | "series" | "av"))
        || !matches!(
            request.get("missing").map(Value::as_str),
            None | Some(Some("" | "unmatched" | "poster" | "summary" | "episode"))
        )
    {
        return Err(invalid("请核对作品类型和筛选条件"));
    }
    let result = query(pool, include_str!("library.sql"), request).await?;
    let count = result["count"].as_u64().unwrap_or_default() as usize;
    if count > MAX_FILES {
        return Err(invalid("超过 30,000 个文件，请在片库中缩小选择范围。"));
    }
    if expected.is_some_and(|size| size != count) {
        return Err(invalid("所选文件已变化或不可用，请刷新后重试"));
    }
    Ok(result)
}
