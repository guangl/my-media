use crate::infrastructure::cache::reads::Reads;
use crate::infrastructure::db::uuid;
use crate::infrastructure::db::{self, Result, invalid, offline};

use crate::infrastructure::db::ValueRow;
use crate::mymedia::v1::{ShelfRequest, ShelfResponse};
use connectrpc::ConnectError;
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Double, Integer, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

/// Prime the home feed and refresh before expiry. Never hold a pooled connection
/// while sleeping, and let foreground reads use the last valid revision.
pub(crate) async fn warm(database: Arc<db::Database>, reads: Arc<Reads>) {
    loop {
        if let Some(pool) = database.configured()
            && pool.state().idle_connections > 0
            && let Ok(pool) = database.ready().await
        {
            let _ = reads
                .warm_home(pool, async |request| handle(pool, request).await)
                .await;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

pub async fn handle(pool: &db::Db, r: ShelfRequest) -> Result<ShelfResponse> {
    let mut conn = db::connection(pool).await?;
    match r.action.as_str() {
        "home" | "list" => {}
        "save" | "delete" | "play" => {
            let list = r
                .playlist
                .as_option()
                .ok_or_else(|| invalid("请选择播放列表"))?;
            if !uuid(&list.id) || list.revision >= i32::MAX as u32 {
                return Err(invalid("片单参数无效"));
            }
            let changed=match r.action.as_str(){
                "save"=>{
                    let ids: Vec<_>=list.items.iter().map(|v|v.to_ascii_lowercase()).collect();
                    if list.title.trim().is_empty() || list.title.len()>300 || list.summary.len()>6000 ||
                       list.title.contains('\0') || list.summary.contains('\0') || ids.len()>5000 ||
                       ids.iter().collect::<HashSet<_>>().len()!=ids.len() ||
                       ids.iter().any(|v|!uuid(v)) || (!list.cover_id.is_empty() && !ids.contains(&list.cover_id.to_ascii_lowercase())){
                        return Err(invalid("检查片单名称、简介、封面和条目"));
                    }
                    let args=[json!(list.id),json!(list.revision),json!(list.title.trim()),json!(list.summary),json!(list.cover_id),json!(list.pinned)];
                    let members=ids.iter().enumerate().map(|(i,id)|json!([id,i+1])).collect::<Vec<_>>();
                    conn.transaction::<_,diesel::result::Error,_>(async |c|{
                        let n=db::batch(include_str!("save.sql"),&args,&["uuid","integer"],&members)?.execute(c).await?;
                        if n==0 {
                            // Compare after ON CONFLICT has locked the latest revision. A replay
                            // must match every member and its position, including the empty list.
                            return Ok(db::batch("WITH incoming(item_id,position) AS (VALUES ($7::uuid, $8::integer))
                                SELECT p.id FROM mymedia.playlist p WHERE p.id=$1::uuid AND NOT p.deleted
                                AND p.revision=$2::integer+1 AND p.title=$3 AND p.summary=$4
                                AND p.cover_id IS NOT DISTINCT FROM NULLIF($5,'')::uuid AND p.pinned=$6::boolean
                                AND NOT EXISTS(SELECT FROM incoming i FULL JOIN
                                (SELECT item_id,position FROM mymedia.playlist_item WHERE playlist_id=$1::uuid) old
                                USING(item_id,position) WHERE i.item_id IS NULL OR old.item_id IS NULL)",
                                &args,&["uuid","integer"],&members)?.load::<ValueRow>(c).await?.len());
                        }
                        sql_query("DELETE FROM mymedia.playlist_item WHERE playlist_id=$1::uuid").bind::<Text,_>(&list.id).execute(c).await?;
                        let rows=ids.iter().enumerate().map(|(i,id)|json!([list.id,id,i+1])).collect::<Vec<_>>();
                        db::insert(c,"INSERT INTO mymedia.playlist_item(playlist_id,item_id,position)",&["uuid","uuid","integer"],&rows).await?;
                        Ok(n)
                    }).await
                },
                "delete"=>sql_query("UPDATE mymedia.playlist SET deleted=true WHERE id=$1::uuid AND revision=$2")
                    .bind::<Text,_>(&list.id).bind::<Integer,_>(list.revision as i32).execute(&mut conn).await,
                _=>{
                    if !uuid(&r.item_id){return Err(invalid("请选择播放条目"));}
                    sql_query("UPDATE mymedia.playlist SET current_id=$2::uuid WHERE id=$1::uuid AND NOT deleted AND EXISTS(SELECT FROM mymedia.playlist_item WHERE playlist_id=$1::uuid AND item_id=$2::uuid)")
                        .bind::<Text,_>(&list.id).bind::<Text,_>(&r.item_id).execute(&mut conn).await
                }
            }.map_err(offline)?;
            if changed == 0 {
                return Err(ConnectError::aborted("片单已变更或条目无效，请重新载入"));
            }
        }
        "favorite" | "unfavorite" => {
            let fav = r
                .favorite
                .as_option()
                .ok_or_else(|| invalid("请选择收藏目标"))?;
            let add = r.action == "favorite";
            if !fav.tmdb_person_id.is_empty()
                && (fav.kind != "person"
                    || !crate::library::providers::valid_person(&fav.tmdb_person_id))
            {
                return Err(invalid("人物编号无效"));
            }
            if !fav.bangumi_character_id.is_empty()
                && (fav.kind != "character"
                    || !crate::library::providers::valid_person(&fav.bangumi_character_id))
            {
                return Err(invalid("角色编号无效"));
            }
            if !(0.0..=253402300799.0).contains(&r.operated_at) {
                return Err(invalid("收藏时间无效"));
            }
            let item = match fav.kind.as_str() {
                "work" if uuid(&fav.item_id) => fav.item_id.as_str(),
                "person" | "character"
                    if !fav.name.trim().is_empty()
                        && fav.name.len() <= 300
                        && !fav.name.contains('\0') =>
                {
                    ""
                }
                _ => return Err(invalid("收藏目标无效")),
            };
            let external = if !fav.tmdb_person_id.is_empty() {
                format!("TMDB:{}", fav.tmdb_person_id)
            } else if !fav.bangumi_character_id.is_empty() {
                format!("BGM:{}", fav.bangumi_character_id)
            } else {
                String::new()
            };
            let outcome = (*conn)
                .transaction::<_, diesel::result::Error, _>(async |conn| {
                    let rows = sql_query(include_str!("favorite.sql"))
                        .bind::<Text, _>(&fav.kind)
                        .bind::<Text, _>(item)
                        .bind::<Text, _>(if item.is_empty() { fav.name.trim() } else { "" })
                        .bind::<Text, _>(&external)
                        .bind::<Bool, _>(add)
                        .bind::<Double, _>(r.operated_at)
                        .load::<FavoriteTarget>(conn)
                        .await?;
                    if rows.is_empty() && add {
                        return Ok(Err(invalid("条目已移除")));
                    }
                    if rows.iter().any(|row| row.future) {
                        return Ok(Err(invalid("收藏时间超前，请检查设备时间")));
                    }
                    for row in rows.into_iter().filter(|row| row.accepted) {
                        if add {
                            sql_query(
                                "INSERT INTO mymedia.favorite(kind,identity,name,item_id,added)
                            SELECT kind,identity,$3,nullif($4,'')::uuid,operated_at
                            FROM mymedia.favorite_clock WHERE kind=$1 AND identity=$2
                            ON CONFLICT(kind,identity) DO UPDATE SET
                            name=excluded.name,item_id=excluded.item_id,added=excluded.added",
                            )
                            .bind::<Text, _>(&fav.kind)
                            .bind::<Text, _>(row.identity)
                            .bind::<Text, _>(row.name)
                            .bind::<Text, _>(item)
                            .execute(conn)
                            .await?;
                        } else {
                            sql_query("DELETE FROM mymedia.favorite WHERE kind=$1 AND identity=$2")
                                .bind::<Text, _>(&fav.kind)
                                .bind::<Text, _>(row.identity)
                                .execute(conn)
                                .await?;
                        }
                    }
                    Ok(Ok(()))
                })
                .await
                .map_err(offline)?;
            outcome?;
        }
        "dismiss" if uuid(&r.item_id) => {
            sql_query("UPDATE mymedia.resume SET dismissed=now() WHERE item_id=$1::uuid")
                .bind::<Text, _>(&r.item_id)
                .execute(&mut conn)
                .await
                .map_err(offline)?;
        }
        _ => return Err(invalid("不支持的片单操作")),
    }
    if r.action == "play" {
        return Ok(ShelfResponse::default());
    }
    // Keep the home feed out of the query planner for ordinary playlist operations.
    let report=conn.build_transaction().read_only().repeatable_read()
        .run::<_,diesel::result::Error,_>(async |c| {
            let mut report=if r.action=="home" {
                let rows=sql_query(crate::infrastructure::db::projection::render(include_str!("read.sql"))).load::<ValueRow>(c).await?;
                ValueRow::with_children(rows,&["continuing","following","unwatched","nextUp","recent","updated","today"],"itemId","recentSeasons")?
            } else {serde_json::json!({})};
            let mut lists:Vec<Value>=Vec::new();
            for row in sql_query(include_str!("lists.sql")).load::<ValueRow>(c).await?{
                let mut list=row.data;
                let id=list.as_object_mut().unwrap().remove("item_id").unwrap();
                if lists.last().is_none_or(|prev|prev["id"]!=list["id"]) {
                    list["items"]=json!([]);
                    lists.push(list);
                }
                if !id.is_null(){lists.last_mut().unwrap()["items"].as_array_mut().unwrap().push(id);}
            }
            report["playlists"]=Value::Array(lists);
            report["favorites"]=ValueRow::all(c,"SELECT kind,name,coalesce(item_id::text,'') AS \"itemId\",
                CASE WHEN kind='character' AND identity LIKE 'BGM:%' THEN substr(identity,5) ELSE '' END AS \"bangumiCharacterId\",
                CASE WHEN kind='person' AND identity LIKE 'TMDB:%' THEN substr(identity,6) ELSE '' END AS \"tmdbPersonId\"
                FROM mymedia.favorite ORDER BY added DESC,identity").await?;
            Ok(report)
        }).await.map_err(offline)?;
    serde_json::from_value(report).map_err(offline)
}

#[derive(QueryableByName)]
struct FavoriteTarget {
    #[diesel(sql_type=Text)]
    identity: String,
    #[diesel(sql_type=Text)]
    name: String,
    #[diesel(sql_type=Bool)]
    accepted: bool,
    #[diesel(sql_type=Bool)]
    future: bool,
}
