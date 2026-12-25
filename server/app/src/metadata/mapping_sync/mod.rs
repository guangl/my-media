// Public mapping snapshot from https://github.com/open-ani/bangumi-tmdb (CC BY 4.0).
use crate::db::TextRow;
use crate::{db, db::Database};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl, SimpleAsyncConnection};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};

pub(crate) mod archive;
mod ratings;
#[cfg(test)]
mod tests;

const BASE: &str = "https://github.com/open-ani/bangumi-tmdb/releases";
type Result<T> = std::result::Result<T, &'static str>;

fn revision(manifest: &Value) -> Result<&str> {
    let id = manifest["sourceCommit"].as_str().unwrap_or_default();
    if manifest["schemaVersion"] != 1
        || manifest["sourceDirty"] != false
        || id.len() != 40
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
        || ["subjects", "episodes"]
            .iter()
            .any(|key| manifest["counts"][key].as_u64().unwrap_or_default() == 0)
    {
        return Err("invalid snapshot manifest");
    }
    Ok(id)
}

async fn download(client: &Client, url: String, max: usize) -> Result<Vec<u8>> {
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "release download failed")?;
    let mut bytes = Vec::new();
    while let Some(part) = response.chunk().await.map_err(|_| "release interrupted")? {
        if bytes.len() + part.len() > max {
            return Err("oversized snapshot");
        }
        bytes.extend_from_slice(&part);
    }
    Ok(bytes)
}

fn verify(bytes: Vec<u8>, expected: &Value) -> Result<String> {
    let digest = Sha256::digest(&bytes);
    if expected.as_str().is_none_or(|s| {
        s.len() != 64
            || !s.bytes().all(|b| b.is_ascii_hexdigit())
            || !digest
                .iter()
                .enumerate()
                .all(|(i, b)| u8::from_str_radix(&s[2 * i..2 * i + 2], 16) == Ok(*b))
    }) {
        return Err("snapshot checksum mismatch");
    }
    String::from_utf8(bytes).map_err(|_| "invalid encoding")
}

async fn sync(pool: &db::Db, base: &str) -> Result<()> {
    let client = Client::builder()
        .user_agent("MyMedia/0.1")
        .timeout(Duration::from_secs(300))
        .redirect(Policy::custom(|attempt| {
            let url = attempt.url();
            let host = url.host_str().unwrap_or_default();
            if attempt.previous().len() < 5
                && url.scheme() == "https"
                && (host == "github.com" || host.ends_with(".githubusercontent.com"))
            {
                attempt.follow()
            } else {
                attempt.error("invalid release redirect")
            }
        }))
        .build()
        .map_err(|_| "http client")?;
    let manifest: Value = serde_json::from_slice(
        &download(
            &client,
            format!("{base}/latest/download/manifest.json"),
            65536,
        )
        .await?,
    )
    .map_err(|_| "invalid manifest JSON")?;
    let id = revision(&manifest)?;
    let current=sql_query("SELECT coalesce((SELECT revision FROM mymedia.anime_mapping_release WHERE singleton),'') AS data")
        .get_result::<TextRow>(&mut db::connection(pool).await.map_err(|_|"pool")?).await.map_err(|_|"read revision")?;
    if current.data == id {
        return Ok(());
    }
    let file = |name: &str, limit| {
        let url = format!("{base}/download/data-{id}/{name}.json");
        let hash = &manifest["files"][format!("{name}.json")]["sha256"];
        let client = &client;
        async move { verify(download(client, url, limit).await?, hash) }
    };
    let subjects = file("subjects", 16 << 20).await?;
    let episodes = file("episodes", 96 << 20).await?;
    let mut conn = db::connection(pool).await.map_err(|_| "pool")?;
    let changed=conn.transaction::<_,diesel::result::Error,_>(async |c|{
        c.batch_execute("SET LOCAL lock_timeout='5s'; SET LOCAL statement_timeout='120s'; SELECT pg_advisory_xact_lock(484917310)").await?;
        let n=sql_query("INSERT INTO mymedia.anime_mapping_release AS r(revision,generated_at,subjects,episodes)
            SELECT $1, ($2::json->>'generatedAt')::timestamptz, ($2::json->'counts'->>'subjects')::integer, ($2::json->'counts'->>'episodes')::integer
            ON CONFLICT(singleton) DO UPDATE SET revision=excluded.revision,generated_at=excluded.generated_at,subjects=excluded.subjects,episodes=excluded.episodes,synced_at=now()
            WHERE r.generated_at<excluded.generated_at AND r.revision<>excluded.revision")
            .bind::<Text,_>(id).bind::<Text,_>(manifest.to_string()).execute(c).await?;
        if n==0{return Ok(false);}
        // Readers see one complete release. Failed validation rolls back the revision too.
        c.batch_execute("CREATE TEMP TABLE new_subject (LIKE mymedia.anime_subject INCLUDING CONSTRAINTS) ON COMMIT DROP; CREATE TEMP TABLE new_episode (LIKE mymedia.anime_episode INCLUDING CONSTRAINTS) ON COMMIT DROP").await?;
        let ns=sql_query("INSERT INTO new_subject SELECT \"bangumiId\", targets FROM json_to_recordset($1::json->'subjects') AS s(\"bangumiId\" integer,targets jsonb) WHERE $1::json->>'schemaVersion'='1'")
            .bind::<Text,_>(subjects).execute(c).await?;
        let ne=sql_query("INSERT INTO new_episode SELECT \"bangumiEpisodeId\",\"bangumiId\",targets FROM json_to_recordset($1::json->'episodes') AS e(\"bangumiEpisodeId\" integer,\"bangumiId\" integer,targets jsonb) WHERE $1::json->>'schemaVersion'='1'")
            .bind::<Text,_>(episodes).execute(c).await?;
        if manifest["counts"]["subjects"]!=ns || manifest["counts"]["episodes"]!=ne{
            return Err(diesel::result::Error::RollbackTransaction);
        }
        let invalid=sql_query("SELECT 1 FROM (
            SELECT targets, false AS episode FROM new_subject
            UNION ALL SELECT targets, true FROM new_episode
        ) source CROSS JOIN LATERAL jsonb_array_elements(targets) t
        WHERE ((t->>'id')::integer>0 AND
               (t->>'type'='movie' OR (t->>'type'='tv' AND
                (NOT source.episode OR ((t->>'season')::integer>=0 AND (t->>'episode')::integer>0)))))
               IS NOT TRUE LIMIT 1").execute(c).await?;
        if invalid!=0{return Err(diesel::result::Error::RollbackTransaction);}
        c.batch_execute("
            ALTER TABLE new_subject ADD PRIMARY KEY(bangumi);
            ALTER TABLE new_episode ADD PRIMARY KEY(bangumi_episode);
            ANALYZE new_subject; ANALYZE new_episode;
            UPDATE mymedia.catalog c SET refresh_at=now(),force_refresh=true
            FROM mymedia.anime_identification i LEFT JOIN mymedia.anime_episode old USING(bangumi_episode)
            LEFT JOIN new_episode fresh ON fresh.bangumi_episode=i.bangumi_episode
            WHERE c.id=i.item_id AND c.fingerprint=i.fingerprint AND NOT c.removed AND NOT c.held
            AND c.claim IS NULL AND c.refresh_hold IS NULL AND c.fields->>'_automatic'='true'
            AND coalesce(c.fields->>'groupId','')='' AND cardinality(c.locked)=0
            AND (old.bangumi,old.targets) IS DISTINCT FROM (fresh.bangumi,fresh.targets);
            WITH unique_links AS (
                SELECT item_id,min(n.bangumi_episode) bid FROM mymedia.anime_identification i
                JOIN new_episode n ON n.targets=jsonb_build_array(i.verified_target)
                WHERE i.bangumi_episode IS NULL GROUP BY item_id HAVING count(*)=1
            ), linked AS (
                UPDATE mymedia.anime_identification i SET bangumi_episode=u.bid FROM unique_links u
                WHERE i.item_id=u.item_id AND i.bangumi_episode IS NULL RETURNING i.item_id,i.fingerprint
            )
            UPDATE mymedia.catalog c SET refresh_at=now(),force_refresh=true FROM linked
            WHERE c.id=linked.item_id AND c.fingerprint=linked.fingerprint AND c.claim IS NULL AND NOT c.held AND NOT c.removed
            AND c.refresh_hold IS NULL AND c.fields->>'_automatic'='true' AND cardinality(c.locked)=0;
            INSERT INTO mymedia.anime_subject AS old SELECT * FROM new_subject
              ON CONFLICT(bangumi) DO UPDATE SET targets=excluded.targets WHERE old.targets<>excluded.targets;
            INSERT INTO mymedia.anime_episode AS old SELECT * FROM new_episode
              ON CONFLICT(bangumi_episode) DO UPDATE SET bangumi=excluded.bangumi, targets=excluded.targets
              WHERE (old.bangumi,old.targets)<>(excluded.bangumi,excluded.targets);
            DELETE FROM mymedia.anime_episode a WHERE NOT EXISTS(SELECT FROM new_episode b WHERE b.bangumi_episode=a.bangumi_episode);
            DELETE FROM mymedia.anime_subject a WHERE NOT EXISTS(SELECT FROM new_subject b WHERE b.bangumi=a.bangumi);
        ").await?;
        Ok(true)
    }).await.map_err(|e|{tracing::warn!(%e,"anime mapping transaction rolled back");"snapshot import"})?;
    if changed {
        tracing::info!(revision = id, "anime mapping synchronized");
    }
    Ok(())
}

pub(crate) async fn monitor(database: Arc<Database>) {
    if std::env::var("MYMEDIA_ANIME_SYNC").as_deref() == Ok("0") {
        return;
    }
    #[cfg(debug_assertions)]
    let fixture = std::env::var("MYMEDIA_MAPPING_FIXTURE_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .map(|port| format!("http://127.0.0.1:{port}"));
    let base = BASE;
    #[cfg(debug_assertions)]
    let base = fixture.as_deref().unwrap_or(base);
    let mut first = true;
    loop {
        if let Ok(pool) = database.ready().await
            && let Ok(mut conn) = db::connection(pool).await
        {
            let due=sql_query("UPDATE mymedia.maintenance SET sync_due=now()+interval '15 minutes' WHERE sync_due<=now() OR $1::boolean")
                .bind::<Text,_>(first.to_string()).execute(&mut conn).await;
            drop(conn);
            if matches!(due, Ok(1)) {
                first = false;
                let result = sync(pool, base).await;
                if let Err(reason) = result {
                    tracing::warn!(reason, "anime mapping sync failed; retry in 15 minutes");
                }
                record(pool, "Bangumi", result).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

async fn record(pool: &db::Db, source: &str, result: Result<()>) {
    let Ok(mut conn) = db::connection(pool).await else {
        return;
    };
    if sql_query("WITH history AS (INSERT INTO mymedia.sync_log(source,result,revision)
        SELECT $1,$2,CASE WHEN $1='Bangumi' THEN (SELECT revision FROM mymedia.anime_mapping_release) END)
        UPDATE mymedia.maintenance SET
        sync_due=CASE WHEN $1='Bangumi' AND sync_due>now() AND $2='成功' THEN now()+interval '1 day' ELSE sync_due END,
        ratings_due=CASE WHEN $1='IMDb' AND ratings_due>now() AND $2='成功' THEN now()+interval '7 days' ELSE ratings_due END")
        .bind::<Text,_>(source).bind::<Text,_>(result.err().unwrap_or("成功")).execute(&mut conn).await.is_err(){tracing::warn!("sync log unavailable");}
}
pub(crate) async fn imdb(database: Arc<Database>) {
    if std::env::var("MYMEDIA_IMDB_SYNC").as_deref() == Ok("0") {
        return;
    }
    loop {
        if let Ok(pool) = database.ready().await
            && let Ok(mut conn) = db::connection(pool).await
        {
            let due=sql_query("UPDATE mymedia.maintenance SET ratings_due=now()+interval '1 hour' WHERE ratings_due<=now() AND EXISTS (SELECT FROM mymedia.catalog WHERE NOT removed AND root NOT LIKE '%/.private-video' AND fields->>'imdb' ~ '^tt[0-9]+$')").execute(&mut conn).await;
            drop(conn);
            if matches!(due, Ok(1)) {
                record(pool, "IMDb", ratings::refresh(pool).await).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}
