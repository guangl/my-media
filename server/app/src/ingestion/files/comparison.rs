use crate::{
    infrastructure::db::ValueRow,
    infrastructure::db::{self, Result, invalid, offline},
    infrastructure::resources,
    library, media,
    media::{inspector, segments::fingerprint::extract},
};
use diesel::{
    sql_query,
    sql_types::{Double, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use media_probe_core::samples::Region;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::time::timeout;

#[derive(Deserialize)]
struct Input {
    id: String,
    root: String,
    path: String,
    fingerprint: String,
    duration: f64,
}

async fn sample(input: &Input) -> Result<Vec<Region>> {
    if !library::check_root(&input.root).is_some_and(|p| Path::new(&input.path).starts_with(p))
        || !media::same(&input.path, &input.fingerprint)
    {
        return Err(invalid("文件已变化，请重新扫描"));
    }
    let mut regions = Vec::new();
    for fraction in [0.2, 0.5, 0.8] {
        if resources::playback_active() {
            return Err(invalid("正在播放，空闲后请继续比对"));
        }
        let start = (input.duration * fraction).round() - 3.;
        let video = extract(&input.path, start, 6., true)
            .await
            .unwrap_or_default();
        let audio = extract(&input.path, start, 6., false)
            .await
            .unwrap_or_default();
        if video.is_empty() && audio.is_empty() {
            return Ok(vec![]);
        }
        regions.push(Region { video, audio });
    }
    Ok(regions)
}

async fn matching_peers(
    pool: &db::Db,
    id: &str,
    input: &Input,
    signature: &[Region],
) -> Result<Vec<Value>> {
    let mut peers = Vec::new();
    let mut cursor = String::new();
    while !signature.is_empty() {
        let rows = sql_query(
            "WITH page AS (SELECT item_id,fingerprint FROM mymedia.media_sample
            WHERE library_id=$1::uuid AND duration BETWEEN $2-1 AND $2+1 AND item_id<>$3::uuid
            AND item_id>coalesce(nullif($4,'')::uuid,'00000000-0000-0000-0000-000000000000')
            ORDER BY item_id LIMIT 128)
            SELECT p.item_id,p.fingerprint,s.position,s.video,s.audio FROM page p
            LEFT JOIN mymedia.sample_slice s USING(item_id) ORDER BY p.item_id,s.position",
        )
        .bind::<Text, _>(id)
        .bind::<Double, _>(input.duration)
        .bind::<Text, _>(&input.id)
        .bind::<Text, _>(&cursor)
        .load::<ValueRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
        let mut candidates: Vec<Vec<Region>> = Vec::new();
        let mut identities = Vec::new();
        for row in rows {
            let v = row.data;
            if v["item_id"] != cursor {
                cursor = v["item_id"].as_str().unwrap().to_owned();
                identities.push((cursor.clone(), v["fingerprint"].clone()));
                candidates.push(Vec::new());
            }
            if !v["position"].is_null() {
                candidates
                    .last_mut()
                    .unwrap()
                    .push(serde_json::from_value(v).map_err(offline)?);
            }
        }
        let count = identities.len();
        let matches = inspector::match_samples(signature, &candidates)
            .await
            .map_err(connectrpc::ConnectError::unavailable)?;
        for ((id, stamp), matched) in identities.into_iter().zip(matches) {
            if matched {
                peers.push(json!({"id":id,"stamp":stamp}));
            }
        }
        if count < 128 {
            break;
        }
    }
    Ok(peers)
}

pub(super) async fn next(pool: &db::Db, id: &str) -> Result<Value> {
    let pending=sql_query("SELECT q.* FROM (
 SELECT id,root,path,fingerprint,probe_duration duration FROM mymedia.review_file r
 WHERE library_id=$1::uuid AND probe_duration >= 30
 AND NOT EXISTS (SELECT FROM mymedia.media_sample s WHERE s.item_id=r.id AND s.fingerprint=r.fingerprint)
 ORDER BY id LIMIT 1) q").bind::<Text,_>(id).load::<ValueRow>(&mut *db::connection(pool).await?).await.map_err(offline)?;
    let Some(row) = pending.into_iter().next() else {
        return Ok(json!({"done":true}));
    };
    let input: Input = serde::Deserialize::deserialize(&row.data).map_err(offline)?;
    let signature = timeout(Duration::from_secs(60), sample(&input))
        .await
        .map_err(|_| invalid("取样超时，请重试"))??;
    if !media::same(&input.path, &input.fingerprint) {
        return Err(invalid("文件已变化，请重新扫描"));
    }
    let peers = matching_peers(pool, id, &input, &signature).await?;
    let mut c = db::connection(pool).await?;
    let n=c.transaction::<_,diesel::result::Error,_>(async |c|{
        let n=sql_query("INSERT INTO mymedia.media_sample(item_id,library_id,fingerprint,duration)
            SELECT id,library_id,fingerprint,$4 FROM mymedia.review_file WHERE library_id=$1::uuid AND id=$2::uuid AND fingerprint=$3
            ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,duration=excluded.duration")
            .bind::<Text,_>(id).bind::<Text,_>(&input.id).bind::<Text,_>(&input.fingerprint).bind::<Double,_>(input.duration).execute(c).await?;
        if n==0{return Ok(0);}
        sql_query("DELETE FROM mymedia.sample_slice WHERE item_id=$1::uuid").bind::<Text,_>(&input.id).execute(c).await?;
        sql_query("DELETE FROM mymedia.sample_match WHERE item_id=$1::uuid").bind::<Text,_>(&input.id).execute(c).await?;
        let slices=signature.iter().enumerate().map(|(i,r)|json!([input.id,i+1,r.video,r.audio])).collect::<Vec<_>>();
        db::insert(c,"INSERT INTO mymedia.sample_slice(item_id,position,video,audio)",&["uuid","integer","numeric[]","numeric[]"],&slices).await?;
        let matches=peers.iter().enumerate().map(|(i,p)|json!([input.id,i+1,p["id"],p["stamp"]])).collect::<Vec<_>>();
        db::insert(c,"INSERT INTO mymedia.sample_match(item_id,position,peer_id,fingerprint)",&["uuid","integer","uuid","text"],&matches).await?;
        Ok(n)
    }).await.map_err(offline)?;
    if n != 1 {
        return Err(invalid("取样时条目已变化"));
    }
    Ok(json!({"done":false,"sampled":!signature.is_empty()}))
}
