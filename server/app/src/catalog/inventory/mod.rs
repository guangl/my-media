use crate::{db, db::TextRow};
use diesel::{
    sql_query,
    sql_types::{Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) mod rollup;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Correction {
    series: String,
    year: String,
    season: i32,
    episode: i32,
    action: String,
}
pub(crate) async fn correct(c: &mut db::Conn, library: &str, change: Correction) -> db::Result<()> {
    let Correction {
        series,
        year,
        season,
        episode,
        action,
    } = change;
    if !crate::db::uuid(library)
        || series.is_empty()
        || series.len() > 4096
        || year.len() > 16
        || series.contains('\0')
        || year.contains('\0')
        || !(-1..=65535).contains(&season)
        || !(0..=65535).contains(&episode)
        || (episode == 0 && !matches!(action.as_str(), "ignore" | "reset"))
        || (season < 0 && episode != 0)
        || !matches!(action.as_str(), "ignore" | "expected" | "present" | "reset")
    {
        return Err(db::invalid("请检查作品、季集和修正方式"));
    }
    let n=sql_query("WITH target AS (SELECT 1 FROM mymedia.catalog WHERE library_id=$1::uuid AND series=$2 AND year=$3 AND NOT removed LIMIT 1),
      cleared AS (DELETE FROM mymedia.episode_override WHERE library_id=$1::uuid AND series=$2 AND year=$3 AND season=$4 AND episode=$5 AND $6='reset' AND EXISTS(SELECT FROM target)),
      saved AS (INSERT INTO mymedia.episode_override SELECT $1::uuid,$2,$3,$4,$5,$6 FROM target WHERE $6<>'reset'
        ON CONFLICT(library_id,series,year,season,episode) DO UPDATE SET action=excluded.action)
      SELECT count(*)::text AS data FROM target")
    .bind::<Text,_>(library).bind::<Text,_>(series).bind::<Text,_>(year).bind::<Integer,_>(season)
    .bind::<Integer,_>(episode).bind::<Text,_>(action).get_result::<TextRow>(c).await.map_err(db::offline)?;
    if n.data == "0" {
        return Err(db::invalid("未找到作品"));
    }
    Ok(())
}

pub(crate) async fn read(c: &mut db::Conn, library: &str) -> db::Result<Value> {
    if !crate::db::uuid(library) {
        return Err(db::invalid("请选择媒体库"));
    }
    c.build_transaction()
        .read_only()
        .repeatable_read()
        .run::<_, diesel::result::Error, _>(async |c| {
            Ok(async {
                let files = rollup::files(c, library).await?;
                Ok(rollup::compute(c, library, &files, true).await?.1)
            }
            .await)
        })
        .await
        .map_err(db::offline)?
}

pub(super) async fn missing(c: &mut db::Conn, library: &str, include: bool) -> db::Result<String> {
    let report = read(c, library).await?;
    let mut works = Vec::new();
    for work in report.as_array().into_iter().flatten() {
        let mut episodes = Vec::new();
        for season in work["seasons"].as_array().into_iter().flatten() {
            let Some(s) = season["season"].as_u64() else {
                continue;
            };
            for ep in season["details"].as_array().into_iter().flatten() {
                if ep["state"] == "missing"
                    && let Some(e) = ep["episode"].as_u64()
                {
                    episodes.push(format!("S{s:02}E{e:02}"));
                }
            }
        }
        if !episodes.is_empty() {
            works.push(
                json!({"series":work["series"],"year":work["year"],"episodes":episodes.join("、")}),
            );
        }
    }
    Ok(json!({"include":include,"works":works}).to_string())
}
