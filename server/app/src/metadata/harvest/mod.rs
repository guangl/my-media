use super::{endpoint, string};
use crate::infrastructure::db::ValueRow;
use crate::library::providers::valid_id;
use crate::{
    infrastructure::db::uuid,
    infrastructure::db::{self, Db, Result, invalid, offline},
    infrastructure::resources,
};
use collect::Library;
use diesel::{
    OptionalExtension, sql_query,
    sql_types::{Array, Bool, Integer, Nullable, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
pub(crate) use export::archive;
use metadata_core::{CAST_FIELDS, OutputOptions};
use metadata_providers::api::{Backend, Validate};
use metadata_providers::folder;
use metadata_providers::harvest::manual::Request;
use metadata_providers::providers::media::MediaProvider;
pub(super) use private::private_movie;
pub(crate) use private::{private_flat_number, private_number_matches, private_organized_stem};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};
use tokio::sync::Mutex;
use uuid::Uuid;

mod apply;
pub(super) mod automatic;
mod collect;
mod export;

mod preview;
mod private;
mod ratings;
mod records;
#[cfg(test)]
#[path = "../../../../tests/app/metadata/harvest/tests.rs"]
mod tests;

pub(super) static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .no_proxy()
        .user_agent("MyMedia/0.1 (home media library)")
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
});

#[derive(Deserialize, Serialize)]
struct Target {
    id: String,
    revision: String,
}
#[derive(Deserialize, Serialize)]
struct Item {
    #[serde(flatten)]
    request: Request,
    #[serde(default)]
    targets: Vec<Target>,
    #[serde(default)]
    export: Option<OutputOptions>,
}
impl Item {
    fn validate_selection(&self) -> Result<()> {
        if self.targets.len() > 500
            || self
                .targets
                .iter()
                .any(|t| !uuid(&t.id) || t.revision.parse::<i64>().is_err())
        {
            return Err(invalid("请核对作品名称、年份和所选条目"));
        }
        if let Some(options) = &self.export {
            options.validate().map_err(invalid)?;
        }
        Ok(())
    }
}

async fn query(pool: &Db, sql: &str, v: &Value) -> Result<Value> {
    let mut conn = db::connection(pool).await?;
    let library = string(&v["library"]);
    let action = v["action"].as_str().unwrap_or("detail");
    if action == "list" {
        let rows = sql_query(sql)
            .bind::<Text, _>(library)
            .bind::<Text, _>(string(&v["batch"]))
            .bind::<Text, _>(string(&v["status"]))
            .bind::<Text, _>(string(&v["kind"]))
            .bind::<Text, _>(string(&v["language"]))
            .bind::<Text, _>(string(&v["q"]))
            .bind::<Integer, _>(
                v["offset"]
                    .as_i64()
                    .unwrap_or_default()
                    .clamp(0, i32::MAX as i64) as i32,
            )
            .load::<ValueRow>(&mut *conn)
            .await
            .map_err(offline)?;
        return requests(&mut conn, rows)
            .await
            .map(ValueRow::list)
            .map_err(offline);
    }
    let mut query = sql_query(sql)
        .bind::<Text, _>(library)
        .bind::<Nullable<Text>, _>(v["id"].as_str())
        .into_boxed::<diesel::pg::Pg>();
    match action {
        "correct" => {
            let ids = v["ids"]
                .as_array()
                .into_iter()
                .flatten()
                .map(string)
                .collect::<Vec<_>>();
            query = query
                .bind::<Text, _>(string(&v["provider"]))
                .bind::<Text, _>(string(&v["external"]))
                .bind::<Array<Text>, _>(ids);
        }
        "detail" => {
            let row = query
                .get_result::<ValueRow>(&mut *conn)
                .await
                .optional()
                .map_err(offline)?
                .ok_or_else(|| invalid("未找到记录或条目已变化"))?;
            return records::read(&mut conn, row.data).await.map_err(offline);
        }
        _ => {
            let plan =
                metadata_core::harvest::transition(action).ok_or_else(|| invalid("操作无效"))?;
            query = query
                .bind::<Text, _>(plan.target)
                .bind::<Text, _>(string(&v["batch"]))
                .bind::<Array<Text>, _>(plan.allowed)
                .bind::<Array<Text>, _>(plan.remember)
                .bind::<Bool, _>(plan.restore)
                .bind::<Bool, _>(plan.reset)
                .bind::<Nullable<Text>, _>(plan.retrying);
        }
    }
    query
        .get_result::<ValueRow>(&mut *conn)
        .await
        .optional()
        .map_err(offline)?
        .map(|row| row.data)
        .ok_or_else(|| invalid("未找到记录或条目已变化"))
}

async fn matching_configured() -> bool {
    match endpoint() {
        Ok(service) => service.matching_configured().await,
        _ => false,
    }
}

fn backend() -> Result<Backend> {
    Ok(Backend::Remote(endpoint()?))
}

pub(crate) async fn command(pool: &Db, mut v: Value) -> Result<Value> {
    let library = string(&v["library"]);
    if !uuid(&library) {
        return Err(invalid("请选择媒体库"));
    }
    let action = string(&v["action"]);
    match action.as_str() {
        "previewLibrary" => preview::library(pool, &v).await,
        "library" => preview::files(&mut *db::connection(pool).await?, &v).await,
        "preview" => {
            let paths = serde_json::from_value(v["paths"].take())
                .map_err(|_| invalid("请提供相对文件路径"))?;
            let preview = tokio::task::spawn_blocking(move || {
                folder::preview_folder(paths, crate::media::video_extension)
            })
            .await
            .map_err(offline)?
            .map_err(|e| invalid(&e))?;
            Ok(json!(preview))
        }
        "settings" => Ok(json!({
            "ai": matching_configured().await,
            "translation": collect::localization::configured()
        })),
        "submit" => submit(pool, library, v).await,
        "list" => query(pool, include_str!("list.sql"), &v).await,
        "detail" => query(pool, DETAIL, &v).await,
        "pause" | "resume" | "cancel" | "retry" => {
            query(pool, include_str!("action.sql"), &v).await
        }
        "correct" => {
            let provider: MediaProvider =
                serde_json::from_value(v["provider"].clone()).map_err(|_| invalid("请选择来源"))?;
            if !valid_id(provider.code(), &string(&v["external"])) {
                return Err(invalid("外部 ID 无效"));
            }
            query(
                pool,
                &db::projection::render(include_str!("correct.sql")),
                &v,
            )
            .await
        }
        "apply" => apply::save(pool, &v).await,
        "validate" => {
            let provider =
                serde_json::from_value(v["provider"].clone()).map_err(|_| invalid("请选择来源"))?;
            backend()?
                .validate(Validate { provider })
                .await
                .map_err(|e| invalid(&e))?;
            Ok(json!({"ok":true}))
        }
        "search" | "suggest" => {
            let mut item: Item =
                serde_json::from_value(v["item"].take()).map_err(|_| invalid("检索条件无效"))?;
            item.validate_selection()?;
            let suggest = action == "suggest";
            let ai = item
                .request
                .search_options(suggest)
                .map_err(|e| invalid(&e))?;
            item.request
                .check(!ai || endpoint().is_ok())
                .map_err(|e| invalid(&e))?;
            let _permit = metadata_providers::source::NETWORK
                .try_acquire()
                .map_err(|_| invalid("来源繁忙，请稍后重试"))?;
            item.request
                .search(&backend()?, suggest)
                .await
                .map_err(|e| invalid(&e))
        }
        _ => Err(invalid("采集操作无效")),
    }
}

const DETAIL: &str =
    "SELECT r.*,h.work_id FROM mymedia.harvest h JOIN mymedia.harvest_record r ON r.job_id=h.id
 WHERE h.id=$2::uuid AND h.library=$1::uuid AND h.status='done'";

async fn run(request: Value) -> std::result::Result<Value, String> {
    let item: Item = serde_json::from_value(request).map_err(|_| "无效任务")?;
    item.request.run(&CLIENT, &Library).await
}

pub(in crate::metadata) async fn step(pool: &Db, gate: &Mutex<()>) -> Result<bool> {
    // A local export may finish offline. Leave queued online collection untouched.
    let online = endpoint().is_ok();
    let guard = gate.lock().await;
    let mut conn = db::connection(pool).await?;
    let row = sql_query(include_str!("claim.sql"))
        .bind::<Bool, _>(resources::playback_active())
        .bind::<Bool, _>(online)
        .get_result::<ValueRow>(&mut *conn)
        .await
        .optional()
        .map_err(offline)?;
    drop(guard);
    let Some(row) = row else { return Ok(false) };
    let mut job = requests(&mut conn, vec![row])
        .await
        .map_err(offline)?
        .remove(0)
        .data;
    drop(conn);
    if job["output"] == "pending" {
        let saved = tokio::time::timeout(Duration::from_secs(100), export::save(pool, &job)).await;
        let path = match saved {
            Ok(Ok(Some(path))) => path,
            // The claim already advanced due by two minutes.
            Ok(Ok(None)) | Err(_) => "pending".to_owned(),
            Ok(Err(_)) => "failed".to_owned(),
        };
        sql_query(
            "UPDATE mymedia.harvest SET output=$3,claim=NULL WHERE id=$1::uuid AND claim=$2::uuid",
        )
        .bind::<Text, _>(string(&job["id"]))
        .bind::<Text, _>(string(&job["claim"]))
        .bind::<Text, _>(path)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        return Ok(true);
    }
    let output =
        match tokio::time::timeout(Duration::from_secs(100), run(job["request"].take())).await {
            Ok(Ok(data)) => data,
            Ok(Err(note)) => json!({"status":"failed","note":note}),
            Err(_) => json!({"status":"failed","note":"采集超时"}),
        };
    db::connection(pool)
        .await?
        .transaction::<_, diesel::result::Error, _>(async |c| {
            let n = sql_query(include_str!("finish.sql"))
                .bind::<Text, _>(string(&job["claim"]))
                .bind::<Text, _>(string(&job["id"]))
                .bind::<Text, _>(string(&output["status"]))
                .bind::<Text, _>(string(&output["note"]))
                .bind::<Nullable<Text>, _>(output["record"]["work_id"].as_str())
                .bind::<Text, _>(metadata_core::harvest::export_status(&string(
                    &output["status"],
                )))
                .execute(c)
                .await?;
            if n == 1 {
                records::store(c, &job["id"], &output).await?;
            }
            Ok(())
        })
        .await
        .map_err(offline)?;
    Ok(true)
}

async fn submit(pool: &Db, library: String, mut v: Value) -> Result<Value> {
    let mut items: Vec<Item> =
        serde_json::from_value(v["items"].take()).map_err(|_| invalid("提交格式无效"))?;
    if items.is_empty() || items.len() > 2000 {
        return Err(invalid("每批提交 1 至 2000 部作品"));
    }
    let configured = matching_configured().await;
    for item in &mut items {
        item.validate_selection()?;
        item.request.submit(configured).map_err(|e| invalid(&e))?;
    }
    let batch = Uuid::new_v4().to_string();
    let mut entries = Vec::with_capacity(items.len());
    let mut lookups = Vec::new();
    let mut selections = Vec::new();
    for item in &items {
        let id = Uuid::new_v4().to_string();
        let v = json!(item);
        let mut targets = Vec::new();
        for (i, t) in item.targets.iter().enumerate() {
            targets.push(&t.id);
            selections.push(json!([id, i + 1, t.id, t.revision]));
        }
        if metadata_providers::harvest::reuse_confirmation(&v) {
            lookups.push(json!([
                entries.len(),
                v["query"],
                v["kind"],
                v["year"],
                v["source_files"],
                targets
            ]));
        }
        entries.push((id, v, item.export.is_some()));
    }
    let mut conn = db::connection(pool).await?;
    (*conn).transaction::<_, diesel::result::Error, _>(async |c| {
        for chunk in lookups.chunks(500){
            let rows=db::batch(include_str!("confirmations.sql"),&[json!(library)],&["integer","text","text","integer","text[]","text[]"],chunk)?
                .load::<ValueRow>(c).await?;
            for row in rows{
                let idx=row.data["idx"].as_u64().ok_or(diesel::result::Error::RollbackTransaction)? as usize;
                let (_,entry,_)=entries.get_mut(idx).ok_or(diesel::result::Error::RollbackTransaction)?;
                metadata_providers::harvest::apply_confirmation(entry,&row.data);
            }
        }
        let jobs=entries.into_iter().map(|(id,v,export)|json!([
            id,
            v["query"],
            v["kind"],
            v["year"],
            v["confirmed"],
            v["source_files"],
            v["provider"],
            v["external"],
            v["languages"],
            v["ai"],
            export,
            v["export"]["metadata"],
            v["export"]["raw"],
            v["export"]["nfo"],
            v["export"]["poster"],
            v["export"]["backdrop"],
            v["export"]["stills"],
            v["export"]["portraits"],
            v["export"]["synopsis"],
            v["export"]["ratings"],
            v["export"]["credits"],
            v["export"]["episodes"],
            v["export"]["prefix"],
            v["export"]["directory"]
        ])).collect::<Vec<_>>();
        for part in jobs.chunks(500) {
            let n=db::batch(include_str!("submit.sql"),&[json!(library),json!(batch)],&["uuid", "text", "text", "integer", "boolean", "text[]", "text", "text", "text[]", "boolean", "boolean", "boolean", "boolean", "boolean", "boolean", "boolean", "boolean", "text[]", "boolean", "boolean", "boolean", "boolean", "text", "text"],part)?.execute(c).await?;
            if n!=part.len(){return Err(diesel::result::Error::RollbackTransaction);}
        }
        db::insert(c,"INSERT INTO mymedia.harvest_selection(job_id,position,item_id,revision)",&["uuid","integer","uuid","text"],&selections).await?;
        let invalid=sql_query("SELECT s.item_id FROM mymedia.harvest_selection s JOIN mymedia.harvest h ON h.id=s.job_id
            WHERE h.batch=$1::uuid AND NOT EXISTS (SELECT FROM mymedia.catalog_item c WHERE c.id=s.item_id
            AND c.library_id=h.library AND c.revision=s.revision::bigint AND NOT c.removed) LIMIT 1")
            .bind::<Text,_>(&batch).get_result::<ValueRow>(c).await.optional()?;
        if invalid.is_some(){return Err(diesel::result::Error::RollbackTransaction);}
        Ok(json!({"batch":batch,"count":items.len()}))
    })
        .await
        .map_err(|_| invalid("提交失败，请重新选择最新条目"))
}

async fn requests(c: &mut db::Conn, mut rows: Vec<ValueRow>) -> diesel::QueryResult<Vec<ValueRow>> {
    let ids = rows
        .iter()
        .map(|row| string(&row.data["id"]))
        .collect::<Vec<_>>();
    let mut selections = std::collections::HashMap::<String, Vec<Value>>::new();
    for mut row in sql_query("SELECT job_id,item_id AS id,revision FROM mymedia.harvest_selection WHERE job_id=ANY($1::uuid[]) ORDER BY position")
        .bind::<Array<Text>,_>(&ids).load::<ValueRow>(c).await? {
        let id=string(&row.data["job_id"]);
        row.data.as_object_mut().unwrap().remove("job_id");
        selections.entry(id).or_default().push(row.data);
    }
    for row in &mut rows {
        let mut request =
            json!({"targets":selections.remove(&string(&row.data["id"])).unwrap_or_default()});
        if row.data["req_has_export"] == true {
            request["export"] = json!({});
        }
        row.data.as_object_mut().unwrap().retain(|name, value| {
            let Some(key) = name.strip_prefix("req_") else {
                return true;
            };
            if !value.is_null() && key != "has_export" {
                if let Some(option) = key.strip_prefix("export_") {
                    request["export"][option] = value.take();
                } else {
                    request[key] = value.take();
                }
            }
            false
        });
        row.data["request"] = request;
    }
    records::choices(c, &ids, &mut rows).await?;
    Ok(rows)
}
