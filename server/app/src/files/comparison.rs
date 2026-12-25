use crate::{
    db::TextRow,
    db::{self, Result, invalid, offline},
    library, media, resources,
    segments::fingerprint::extract,
};
use diesel::{
    sql_query,
    sql_types::{Double, Text},
};
use diesel_async::RunQueryDsl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path, time::Duration};
use tokio::time::timeout;

#[derive(Serialize, Deserialize)]
struct Region {
    video: Vec<u64>,
    audio: Vec<u64>,
}

fn similar(a: &[u64], b: &[u64], tolerance: u32) -> bool {
    // Allow a single quarter-second frame of decoder lead-in.
    [(0, 0), (1, 0), (0, 1)].into_iter().any(|(i, j)| {
        let mut distinct = HashSet::new();
        let mut count = 0;
        for (&x, &y) in a.iter().skip(i).zip(b.iter().skip(j)) {
            if x != 0 && y != 0 && (x ^ y).count_ones() <= tolerance {
                distinct.insert(x);
                count += 1;
            }
        }
        distinct.len() >= 4 && count >= 16
    })
}

fn matches(a: &[Region], b: &[Region]) -> bool {
    a.len() == 3
        && b.len() == 3
        && a.iter()
            .zip(b)
            .all(|(x, y)| similar(&x.video, &y.video, 5) || similar(&x.audio, &y.audio, 1))
}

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

#[derive(Deserialize)]
struct Peer {
    id: String,
    fingerprint: String,
    signature: Vec<Region>,
}
pub(super) async fn next(pool: &db::Db, id: &str) -> Result<Value> {
    let pending=sql_query("SELECT row_to_json(q)::text data FROM (
 SELECT id,root,path,fingerprint,(media_info->>'duration')::float8 duration FROM mymedia.review_file r
 WHERE library_id=$1::uuid AND (media_info->>'duration')::float8 >= 30
 AND NOT EXISTS (SELECT FROM mymedia.media_sample s WHERE s.item_id=r.id AND s.fingerprint=r.fingerprint)
 ORDER BY id LIMIT 1) q").bind::<Text,_>(id).load::<TextRow>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let Some(row) = pending.into_iter().next() else {
        return Ok(json!({"done":true}));
    };
    let input: Input = serde_json::from_str(&row.data).map_err(offline)?;
    let signature = timeout(Duration::from_secs(60), sample(&input))
        .await
        .map_err(|_| invalid("取样超时，请重试"))??;
    if !media::same(&input.path, &input.fingerprint) {
        return Err(invalid("文件已变化，请重新扫描"));
    }
    let mut peers = Vec::new();
    let mut c = db::connection(pool).await?;
    let mut cursor = String::new();
    while !signature.is_empty() {
        let rows=sql_query("SELECT row_to_json(q)::text data FROM (
 SELECT item_id id,fingerprint,signature FROM mymedia.media_sample WHERE library_id=$1::uuid
 AND duration BETWEEN $2-1 AND $2+1 AND item_id<>$3::uuid AND item_id>coalesce(nullif($4,'')::uuid,'00000000-0000-0000-0000-000000000000')
 ORDER BY item_id LIMIT 128) q")
 .bind::<Text,_>(id).bind::<Double,_>(input.duration).bind::<Text,_>(&input.id).bind::<Text,_>(&cursor).load::<TextRow>(&mut c).await.map_err(offline)?;
        for row in &rows {
            let peer: Peer = serde_json::from_str(&row.data).map_err(offline)?;
            if matches(&signature, &peer.signature) {
                peers.push(json!({"id":peer.id,"stamp":peer.fingerprint}));
            }
            cursor = peer.id;
        }
        if rows.len() < 128 {
            break;
        }
    }
    let n=sql_query("INSERT INTO mymedia.media_sample(item_id,library_id,fingerprint,duration,signature,peers)
 SELECT id,library_id,fingerprint,$4,$5::jsonb,$6::jsonb FROM mymedia.review_file WHERE library_id=$1::uuid AND id=$2::uuid AND fingerprint=$3
 ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,duration=excluded.duration,signature=excluded.signature,peers=excluded.peers")
 .bind::<Text,_>(id).bind::<Text,_>(input.id).bind::<Text,_>(input.fingerprint).bind::<Double,_>(input.duration)
 .bind::<Text,_>(json!(signature).to_string()).bind::<Text,_>(json!(peers).to_string()).execute(&mut c).await.map_err(offline)?;
    if n != 1 {
        return Err(invalid("取样时条目已变化"));
    }
    Ok(json!({"done":false,"sampled":!signature.is_empty()}))
}
