use crate::db::{self, Result, invalid, offline};
use crate::metadata::people;
use crate::mymedia::v1::{ShelfRequest, ShelfResponse};
use crate::viewing::Data;
use connectrpc::ConnectError;
use diesel::{
    sql_query,
    sql_types::{Array, Bool, Integer, Text},
};
use diesel_async::RunQueryDsl;
use std::collections::HashSet;

pub(crate) fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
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
                    sql_query(include_str!("save.sql")).bind::<Text,_>(&list.id)
                        .bind::<Integer,_>(list.revision as i32).bind::<Text,_>(list.title.trim())
                        .bind::<Text,_>(&list.summary).bind::<Text,_>(&list.cover_id)
                        .bind::<Array<Text>,_>(ids).bind::<Bool,_>(list.pinned)
                        .execute(&mut conn).await
                },
                "delete"=>sql_query("UPDATE mymedia.playlist SET deleted=true WHERE id=$1::uuid AND revision=$2")
                    .bind::<Text,_>(&list.id).bind::<Integer,_>(list.revision as i32).execute(&mut conn).await,
                _=>{
                    if !uuid(&r.item_id){return Err(invalid("请选择播放条目"));}
                    sql_query("UPDATE mymedia.playlist SET current_id=$2::uuid WHERE id=$1::uuid AND NOT deleted AND $2::uuid=ANY(items)")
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
                && (fav.kind != "person" || !people::valid(&fav.tmdb_person_id))
            {
                return Err(invalid("人物编号无效"));
            }
            match fav.kind.as_str() {
                "work" if uuid(&fav.item_id) => {
                    let sql = if add {
                        "INSERT INTO mymedia.favorite(kind,identity,name,item_id)
                        SELECT 'work',mymedia.work_key(library_id,series,year,id),coalesce(nullif(series,''),fields->>'title',path),id
                        FROM mymedia.catalog WHERE id=$1::uuid AND NOT removed
                        ON CONFLICT(kind,identity) DO UPDATE SET item_id=excluded.item_id,name=excluded.name"
                    } else {
                        "DELETE FROM mymedia.favorite WHERE kind='work' AND (item_id=$1::uuid OR identity=(SELECT mymedia.work_key(library_id,series,year,id) FROM mymedia.catalog WHERE id=$1::uuid))"
                    };
                    let n = sql_query(sql)
                        .bind::<Text, _>(&fav.item_id)
                        .execute(&mut conn)
                        .await
                        .map_err(offline)?;
                    if add && n == 0 {
                        return Err(invalid("条目已移除"));
                    }
                }
                "person" | "character"
                    if !fav.name.trim().is_empty()
                        && fav.name.len() <= 300
                        && !fav.name.contains('\0') =>
                {
                    let sql = if add {
                        "INSERT INTO mymedia.favorite(kind,identity,name) VALUES($1,
                         CASE WHEN $3='' THEN lower($2) ELSE 'TMDB:'||$3 END,$2)
                         ON CONFLICT(kind,identity) DO UPDATE SET name=excluded.name"
                    } else {
                        "DELETE FROM mymedia.favorite WHERE kind=$1 AND identity=
                         CASE WHEN $3='' THEN lower($2) ELSE 'TMDB:'||$3 END"
                    };
                    sql_query(sql)
                        .bind::<Text, _>(&fav.kind)
                        .bind::<Text, _>(fav.name.trim())
                        .bind::<Text, _>(&fav.tmdb_person_id)
                        .execute(&mut conn)
                        .await
                        .map_err(offline)?;
                }
                _ => return Err(invalid("收藏目标无效")),
            }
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
    let row = sql_query(include_str!("read.sql"))
        .bind::<Bool, _>(r.action == "home")
        .get_result::<Data>(&mut conn)
        .await
        .map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
}
