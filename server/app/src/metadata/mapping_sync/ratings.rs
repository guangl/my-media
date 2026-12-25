use super::{Result, download};
use crate::{db, db::TextRow};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use flate2::read::GzDecoder;
use reqwest::{Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read},
    time::Duration,
};

pub(super) fn parse(input: impl BufRead, ids: &HashSet<String>) -> Result<Vec<Value>> {
    let mut lines = input.lines();
    if lines.next().and_then(std::result::Result::ok).as_deref()
        != Some("tconst\taverageRating\tnumVotes")
    {
        return Err("IMDb 格式错误");
    }
    let mut out = Vec::new();
    for line in lines {
        let line = line.map_err(|_| "IMDb 文件损坏")?;
        let mut fields = line.split('\t');
        let Some(id) = fields.next().filter(|id| ids.contains(*id)) else {
            continue;
        };
        let rating = fields
            .next()
            .filter(|v| v.parse::<f32>().is_ok_and(|n| (0.0..=10.0).contains(&n)))
            .ok_or("IMDb 评分异常")?;
        let count = fields
            .next()
            .filter(|v| v.parse::<u64>().is_ok())
            .ok_or("IMDb 票数异常")?;
        out.push(json!({"id":id,"score":rating,"votes":count}));
    }
    Ok(out)
}

pub(super) async fn refresh(pool: &db::Db) -> Result<()> {
    let ids=sql_query("SELECT DISTINCT fields->>'imdb' data FROM mymedia.catalog WHERE NOT removed AND root NOT LIKE '%/.private-video' AND fields->>'imdb' ~ '^tt[0-9]+$'")
 .load::<TextRow>(&mut db::connection(pool).await.map_err(|_|"pool")?).await.map_err(|_|"catalog")?.into_iter().map(|row|row.data).collect();
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|_| "client")?;
    let bytes = download(
        &client,
        "https://datasets.imdbws.com/title.ratings.tsv.gz".into(),
        32 << 20,
    )
    .await
    .map_err(|_| "IMDb 下载失败")?;
    let data = tokio::task::spawn_blocking(move || {
        let mut reader = BufReader::new(GzDecoder::new(bytes.as_slice()).take(128 << 20));
        let parsed = parse(&mut reader, &ids)?;
        if reader.get_ref().limit() == 0 {
            return Err("IMDb 文件过大");
        }
        Ok(parsed)
    })
    .await
    .map_err(|_| "IMDb 解析失败")??;
    sql_query("UPDATE mymedia.catalog c SET fields=fields||jsonb_build_object('imdbScore',r.score,'imdbVotes',r.votes),revision=revision+1
 FROM json_to_recordset($1::json) r(id text,score text,votes text)
 WHERE NOT removed AND NOT held AND claim IS NULL AND root NOT LIKE '%/.private-video' AND fields->>'imdb'=r.id
 AND NOT locked && ARRAY['imdbScore','imdbVotes'] AND (fields->>'imdbScore',fields->>'imdbVotes') IS DISTINCT FROM (r.score,r.votes)")
 .bind::<Text,_>(json!(data).to_string()).execute(&mut db::connection(pool).await.map_err(|_|"pool")?).await.map_err(|_|"IMDb 写入失败")?;
    Ok(())
}
