// Public mapping snapshot from https://github.com/open-ani/bangumi-tmdb (CC BY 4.0).
use super::Data;
use crate::{System, db};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl, SimpleAsyncConnection};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};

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
        .get_result::<Data>(&mut db::connection(pool).await.map_err(|_|"pool")?).await.map_err(|_|"read revision")?;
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

pub(crate) async fn monitor(system: Arc<System>) {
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
    loop {
        let delay = match system.ready().await {
            Err(_) => 15,
            Ok(pool) => match sync(pool, base).await {
                Ok(()) => 86400,
                Err(reason) => {
                    tracing::warn!(reason, "anime mapping sync failed; retry in 15 minutes");
                    900
                }
            },
        };
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
}
