use crate::infrastructure::db::TextRow;
use crate::infrastructure::db::ValueRow;
use crate::{
    infrastructure::db,
    infrastructure::db::{Result, invalid, offline},
    mymedia::v1::{WatchStateRequest, WatchStateResponse},
};
use diesel::{
    sql_query,
    sql_types::{Array, BigInt, Bool, Double, Text},
};
use diesel_async::RunQueryDsl;

mod bookmarks;

pub async fn handle(pool: &db::Db, r: WatchStateRequest) -> Result<WatchStateResponse> {
    if (r.history_from != 0.0 || r.history_until != 0.0)
        && (r.action != "history"
            || !(0.0..=253402300799.0).contains(&r.history_from)
            || !(0.0..=253402300799.0).contains(&r.history_until)
            || r.history_from >= r.history_until)
    {
        return Err(invalid("观看日期范围无效"));
    }
    if matches!(
        r.action.as_str(),
        "bookmarks" | "saveBookmark" | "deleteBookmark"
    ) {
        return bookmarks::handle(pool, r).await;
    }
    let mut c = db::connection(pool).await?;
    let mut reply = WatchStateResponse::default();
    match r.action.as_str() {
        "clock" => {
            // Match the database clock used for online session and mark ordering.
            let row = sql_query("SELECT extract(epoch FROM clock_timestamp())::text AS data")
                .get_result::<TextRow>(&mut *c)
                .await
                .map_err(offline)?;
            reply.latest_unix = row.data.parse().map_err(offline)?;
        }
        "progress" => {
            if r.sequence == 0
                || ![r.position, r.elapsed, r.speed]
                    .iter()
                    .all(|x| x.is_finite() && *x >= 0.)
                || r.elapsed > 604800.
                || r.speed != 0. && !(0.5..=2.).contains(&r.speed)
                || r.audio.len() + r.subtitle.len() > 128
            {
                return Err(invalid("无效的播放位置、时长或速度"));
            }
            if !r.offline_source.is_empty() {
                if !(0.0..=253402300799.0).contains(&r.offline_started)
                    || r.offline_started <= 0.0
                    || r.session == r.offline_source
                {
                    return Err(invalid("离线观看时间或会话无效"));
                }
                // Derive the file and cut from the server's original session. A replay
                // can only update the same offline session, never an unrelated one.
                let created = sql_query(
                    "INSERT INTO mymedia.play_session AS p
                    (id,file_id,item_id,device,duration,watch_key,started_at,superseded)
                    SELECT $1::uuid,file_id,item_id,device,duration,watch_key,to_timestamp($3),superseded
                    FROM mymedia.play_session WHERE id=$2::uuid AND item_id=$4::uuid
                    AND to_timestamp($3) <= now()+interval '5 minutes'
                    ON CONFLICT(id) DO UPDATE SET id=p.id
                    WHERE p.item_id=excluded.item_id AND p.started_at=excluded.started_at
                    AND p.file_id=excluded.file_id AND p.device=excluded.device
                    AND p.watch_key=excluded.watch_key",
                )
                .bind::<Text, _>(&r.session)
                .bind::<Text, _>(&r.offline_source)
                .bind::<Double, _>(r.offline_started)
                .bind::<Text, _>(&r.item_id)
                .execute(&mut c)
                .await
                .map_err(offline)?;
                if created == 0 {
                    return Err(invalid("离线播放来源或会话无效"));
                }
            }
            // One cumulative snapshot per session. Delayed retries may complete
            // older history entries but never replace a newer session's resume.
            let out=sql_query("WITH saved AS (
              UPDATE mymedia.play_session SET sequence=$2,position=least(duration,$3),elapsed=greatest(elapsed,$4),
               watched=$5,speed=coalesce(nullif($6,0),1),audio=$7,subtitle=$8,updated=now()
               WHERE id=$1::uuid AND sequence<$2 AND item_id IS NOT NULL RETURNING *
            ), applied AS (
              INSERT INTO mymedia.resume AS r(watch_key,item_id,session,started,position,watched,speed,audio,subtitle)
              SELECT watch_key,item_id,id,started_at,position,watched,speed,audio,subtitle FROM saved
              WHERE NOT superseded AND NOT EXISTS(SELECT FROM mymedia.acquisition_switch sw WHERE sw.item_id=saved.item_id::text)
              ON CONFLICT(watch_key) DO UPDATE SET item_id=excluded.item_id,session=excluded.session,
              position=excluded.position,started=excluded.started,watched=excluded.watched,updated=now(),
              speed=excluded.speed,audio=excluded.audio,subtitle=excluded.subtitle
              WHERE r.started<excluded.started OR (r.started=excluded.started AND r.session=excluded.session)
            ) SELECT (SELECT count(*) FROM saved)::text AS data FROM mymedia.play_session WHERE id=$1::uuid")
             .bind::<Text,_>(&r.session).bind::<BigInt,_>(i64::from(r.sequence)).bind::<Double,_>(r.position)
             .bind::<Double,_>(r.elapsed).bind::<Bool,_>(r.watched).bind::<Double,_>(r.speed)
             .bind::<Text,_>(&r.audio).bind::<Text,_>(&r.subtitle)
             .load::<TextRow>(&mut *c).await.map_err(offline)?;
            reply.affected = out
                .first()
                .ok_or_else(|| invalid("播放会话不存在"))?
                .data
                .parse()
                .unwrap_or_default();
        }
        "mark" => {
            if !matches!(r.scope.as_str(), "item" | "season" | "series" | "before") {
                return Err(invalid("请选择集、季或整剧"));
            }
            if !(0.0..=253402300799.0).contains(&r.offline_started)
                || (r.offline_started != 0.0 && r.scope != "item")
            {
                return Err(invalid("离线标记时间或范围无效"));
            }
            reply.affected=sql_query("INSERT INTO mymedia.resume AS prev(watch_key,item_id,started,watched)
              SELECT DISTINCT ON (mymedia.cut_key(c.library_id,c.path,c.manual_cut)) mymedia.cut_key(c.library_id,c.path,c.manual_cut),c.id,
                CASE WHEN $4::float8=0 THEN now() ELSE to_timestamp($4) END,$3
              FROM mymedia.catalog_item c JOIN mymedia.catalog_item s ON s.library_id=c.library_id AND s.id=$1::uuid
              WHERE NOT c.removed AND NOT s.removed AND c.library_id NOT IN (SELECT id FROM mymedia.library WHERE kind IN ('music','novel','comic')) AND
              (($2='item' AND c.id=s.id) OR (c.series=s.series AND c.year=s.year AND
              ($2='series' OR ($2='season' AND c.season=s.season) OR
               ($2='before' AND (nullif(c.season,'')::int,nullif(c.episode,'')::int)<(nullif(s.season,'')::int,nullif(s.episode,'')::int)))))
              AND to_timestamp($4)<=now()+interval '5 minutes'
              ON CONFLICT(watch_key) DO UPDATE SET started=excluded.started,updated=now(),watched=excluded.watched,position=0,session=NULL
              WHERE prev.started<excluded.started")
             .bind::<Text,_>(&r.item_id).bind::<Text,_>(&r.scope).bind::<Bool,_>(r.watched).bind::<Double,_>(r.offline_started)
             .execute(&mut c).await.map_err(offline)? as u32;
        }
        "remove" => {
            if r.sessions.is_empty() || r.sessions.len() > 100 {
                return Err(invalid("请选择 1 到 100 条观看记录"));
            }
            reply.affected = sql_query(
                "UPDATE mymedia.play_session SET hidden=true WHERE id::text=ANY($1) AND NOT hidden",
            )
            .bind::<Array<Text>, _>(r.sessions)
            .execute(&mut c)
            .await
            .map_err(offline)? as u32;
        }
        "history" | "resume" => {
            if r.action == "resume" && r.item_id.is_empty() {
                return Err(invalid("请选择条目"));
            }
            let rows=sql_query("WITH target AS (
                SELECT mymedia.cut_key(library_id,path,manual_cut) AS key FROM mymedia.catalog_item WHERE id=nullif($1,'')::uuid
              ), history AS (
                SELECT * FROM mymedia.play_session WHERE sequence>0 AND NOT hidden
                AND ($1='' OR watch_key=(SELECT key FROM target))
                AND ($5::float8=0 OR (started_at >= to_timestamp($4) AND started_at < to_timestamp($5)))
              ), page AS (
                SELECT id,item_id,started_at,updated,position,duration,elapsed,device,watched,speed,audio,subtitle FROM history
                WHERE $2='history' AND ($3='' OR (started_at,id)<(SELECT started_at,id FROM mymedia.play_session WHERE id=nullif($3,'')::uuid))
                ORDER BY started_at DESC,id DESC LIMIT 51
              ), items AS (
                SELECT * FROM page UNION ALL
                SELECT r.session,r.item_id,r.started,r.updated,r.position,coalesce(s.duration,0),0,'',r.watched,r.speed,r.audio,r.subtitle
                FROM mymedia.resume r LEFT JOIN mymedia.play_session s ON s.id=r.session
                WHERE $2='resume' AND r.watch_key=(SELECT key FROM target)
              ), totals AS (
                SELECT count(*) AS count,coalesce(sum(elapsed),0) AS elapsed,
                  coalesce(extract(epoch FROM min(started_at)),0) AS \"firstUnix\",
                  coalesce(extract(epoch FROM max(updated)),0) AS \"latestUnix\",
                  coalesce(min(started_at)::text,'') AS first, coalesce(max(updated)::text,'') AS latest
                FROM history
              )
              SELECT t.*,coalesce(i.id::text,'') AS session,i.item_id AS \"itemId\",
                coalesce(nullif(c.meta_title,''),c.series)||CASE WHEN c.episode<>'' THEN ' S'||c.season||'E'||c.episode ELSE '' END AS title,
                extract(epoch FROM i.started_at) AS \"startedUnix\",i.started_at::text AS started,i.updated::text,
                i.position,i.duration,i.elapsed AS played,i.device,i.watched,i.speed,i.audio,i.subtitle
              FROM totals t LEFT JOIN (items i JOIN mymedia.catalog_item c ON c.id=i.item_id) ON true
              ORDER BY i.started_at DESC,i.id DESC")
              .bind::<Text,_>(&r.item_id).bind::<Text,_>(&r.action).bind::<Text,_>(&r.after)
              .bind::<Double,_>(r.history_from).bind::<Double,_>(r.history_until)
              .load::<ValueRow>(&mut *c).await.map_err(offline)?;
            reply = serde_json::from_value(rows[0].data.clone()).map_err(offline)?;
            for mut row in rows {
                if !row.data["itemId"].is_null() {
                    row.data["elapsed"] = row.data["played"].take();
                    reply
                        .records
                        .push(serde_json::from_value(row.data).map_err(offline)?);
                }
            }
            if reply.records.len() > 50 {
                reply.records.truncate(50);
                reply.next = reply.records[49].session.clone();
            }
        }
        _ => return Err(invalid("未知观看操作")),
    }
    Ok(reply)
}
