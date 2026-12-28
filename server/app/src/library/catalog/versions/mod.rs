use crate::infrastructure::db::ValueRow;
use crate::{
    infrastructure::db::TextRow,
    infrastructure::db::uuid,
    infrastructure::db::{self, Result, invalid, offline},
};
use diesel::{QueryableByName, result::Error, sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(QueryableByName)]
struct VersionMove {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    old_key: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Options {
    item: String,
    device: String,
    max_height: u32,
    max_mbps: u32,
    codecs: String,
}
#[derive(Deserialize, Serialize)]
struct Item {
    id: String,
    revision: String,
}
#[derive(Deserialize)]
pub(crate) struct Change {
    action: String,
    items: Vec<Item>,
    #[serde(default)]
    device: String,
}

fn device(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
}

pub(crate) async fn read(c: &mut db::Conn, lib: &str, q: Options) -> Result<Value> {
    if !uuid(lib)
        || !uuid(&q.item)
        || (!q.device.is_empty() && !device(&q.device))
        || q.codecs.len() > 256
    {
        return Err(invalid("请选择文件并检查设备参数"));
    }
    let rows = c
        .build_transaction()
        .read_only()
        .repeatable_read()
        .run::<_, Error, _>(async |conn| {
            let mut rows = sql_query(include_str!("read.sql"))
                .bind::<Text, _>(lib)
                .bind::<Text, _>(&q.item)
                .bind::<Text, _>(&q.device)
                .load::<ValueRow>(conn)
                .await?;
            db::probe::load(conn, &mut rows).await?;
            Ok(rows)
        })
        .await
        .map_err(offline)?;
    if rows.is_empty() {
        return Err(invalid("影片已移除或不在当前库"));
    }
    let mut versions = Vec::new();
    let mut preferred = None;
    let mut best = None;
    for mut row in rows {
        row.data["info"] = row.media_info();
        let mut v = row.data;
        let info = &v["info"];
        let height = info["height"].as_u64();
        let duration = info["duration"].as_f64().unwrap_or_default();
        let rate = v["bytes"]
            .as_f64()
            .filter(|_| duration > 0.)
            .map(|b| b * 8. / duration / 1e6);
        let supported = q.codecs.is_empty()
            || q.codecs.split(',').any(|s| {
                !s.trim().is_empty()
                    && info["video"]
                        .as_str()
                        .is_some_and(|k| k.eq_ignore_ascii_case(s.trim()))
            });
        let eligible = v["playable"] == true
            && supported
            && (q.max_height == 0 || height.is_some_and(|h| h <= q.max_height as u64))
            && (q.max_mbps == 0 || rate.is_some_and(|r| r <= f64::from(q.max_mbps)));
        let favorite = !v["chosen"].is_null() && preferred.is_none();
        if favorite {
            preferred = Some(v["id"].clone())
        }
        if eligible {
            let score = (
                favorite,
                height.unwrap_or_default(),
                (rate.unwrap_or_default() * 1000.) as u64,
            );
            if best.as_ref().is_none_or(|(old, _)| score > *old) {
                best = Some((score, v["id"].clone()))
            }
        }
        v["mbps"] = json!(rate);
        v["eligible"] = json!(eligible);
        versions.push(v);
    }
    Ok(json!({"versions":versions,"preferred":preferred,"recommended":best.map(|(_,id)|id)}))
}

pub(crate) async fn change(c: &mut db::Conn, lib: &str, r: Change) -> Result<Value> {
    let n = r.items.len();
    let action = r.action.as_str();
    if !uuid(lib)
        || !(1..=100).contains(&n)
        || r.items
            .iter()
            .any(|i| !uuid(&i.id) || i.revision.parse::<i64>().is_err())
        || r.items
            .iter()
            .map(|i| i.id.to_ascii_lowercase())
            .collect::<HashSet<_>>()
            .len()
            != n
        || !match action {
            "merge" => n >= 2,
            "split" => true,
            "prefer" | "clear" => n == 1 && device(&r.device),
            _ => false,
        }
    {
        return Err(invalid("请选择同一媒体库中的有效版本"));
    }
    c.transaction::<_,Error,_>(async |conn|{
 sql_query("SELECT id::text data FROM mymedia.library WHERE id=$1::uuid AND NOT retired AND kind IN ('movie','series','anime','documentary') FOR UPDATE")
 .bind::<Text,_>(lib).get_result::<TextRow>(conn).await?;
 if matches!(action,"prefer"|"clear"){
 let item=&r.items[0];
 let key=sql_query("SELECT mymedia.cut_key(library_id,path,manual_cut) data FROM mymedia.catalog_item WHERE library_id=$1::uuid AND id=$2::uuid AND NOT removed AND revision=$3::text::bigint FOR UPDATE")
 .bind::<Text,_>(lib).bind::<Text,_>(&item.id).bind::<Text,_>(&item.revision).get_result::<TextRow>(conn).await?;
 sql_query("DELETE FROM mymedia.preferred_version p USING mymedia.catalog_item c WHERE c.id=p.item_id AND p.device=$1 AND mymedia.cut_key(c.library_id,c.path,c.manual_cut)=$2")
 .bind::<Text,_>(&r.device).bind::<Text,_>(key.data).execute(conn).await?;
 if action=="prefer"{
 sql_query("INSERT INTO mymedia.preferred_version(item_id,device) VALUES($1::uuid,$2)").bind::<Text,_>(&item.id).bind::<Text,_>(&r.device).execute(conn).await?;
 }
 }else{
 let mut query=sql_query(db::values(include_str!("change.sql"),2,&["uuid","bigint"],r.items.len()))
     .bind::<Text,_>(lib).bind::<Text,_>(action).into_boxed::<diesel::pg::Pg>();
 for item in &r.items {
     query=query.bind::<Text,_>(&item.id).bind::<Text,_>(&item.revision);
 }
 let moved=query.load::<VersionMove>(conn).await?;
 if moved.is_empty() { return Err(Error::NotFound); }
 let mut query=sql_query(db::values(include_str!("remaining.sql"),0,&["uuid","text"],moved.len())).into_boxed::<diesel::pg::Pg>();
 for item in moved {
     query=query.bind::<Text,_>(item.id).bind::<Text,_>(item.old_key);
 }
 query.execute(conn).await?;
 }
 Ok(())
 }).await.map_err(|e|match e {Error::NotFound=>invalid("文件已变化或季集不一致，请刷新后重试"),_=>offline(e)})?;
    Ok(json!({"affected":n}))
}
