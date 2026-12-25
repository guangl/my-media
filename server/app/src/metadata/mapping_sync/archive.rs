// Bangumi Archive (CC BY-SA). Read only the three JSONL members, never extract paths.
use super::Result;
use crate::db::TextRow;
use crate::{db, db::Database};
use chrono::NaiveDate;
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl, SimpleAsyncConnection};
use regex::Regex;
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufRead, BufReader, Read},
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use zip::ZipArchive;

#[derive(Serialize)]
struct Show {
    subject: u32,
    title: String,
    original: String,
    platform: &'static str,
    premiere: Option<String>,
    expected: Option<u32>,
    episodes: Vec<Episode>,
    sequels: BTreeSet<u32>,
}
#[derive(Serialize)]
struct Episode {
    id: u32,
    number: u32,
    air: Option<String>,
}

fn number(v: &Value) -> Option<u32> {
    v.as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0 && *n <= i32::MAX as u32)
}
fn date(v: &Value) -> Option<String> {
    v.as_str()?.parse::<NaiveDate>().ok().map(|d| d.to_string())
}
fn rows(zip: &mut ZipArchive<File>, name: &str, mut visit: impl FnMut(Value)) -> Result<()> {
    let indices: Vec<_> = zip
        .file_names()
        .enumerate()
        .filter(|(_, n)| n.as_ref().is_ok_and(|s| s.rsplit('/').next() == Some(name)))
        .map(|(i, _)| i)
        .collect();
    let [index] = indices.as_slice() else {
        return Err("missing or duplicate archive member");
    };
    let file = zip.by_index(*index).map_err(|_| "archive member")?;
    if file.size() > 8_000_000_000 {
        return Err("oversize archive member");
    }
    let mut r = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        if r.by_ref()
            .take(4_194_304)
            .read_until(b'\n', &mut line)
            .map_err(|_| "archive read")?
            == 0
        {
            break;
        }
        if line.len() >= 4_194_304 {
            return Err("archive line too large");
        }
        visit(serde_json::from_slice(&line).map_err(|_| "invalid JSONL")?);
    }
    Ok(())
}

fn parse(file: File) -> Result<Vec<Show>> {
    static COUNT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^\|\s*(?:话数|話數|集数|集數)\s*=\s*([0-9]+)\s*$").unwrap()
    });
    let mut zip = ZipArchive::new(file).map_err(|_| "invalid archive")?;
    let mut shows = BTreeMap::new();
    rows(&mut zip, "subject.jsonlines", |r| {
        if r["type"] != 2 || r["nsfw"] == true || r["nsfw"] == 1 {
            return;
        }
        let Some(subject) = number(&r["id"]) else {
            return;
        };
        let platform = match r["platform"].as_i64() {
            Some(1) => "TV",
            Some(2) => "OVA",
            Some(5) => "WEB",
            Some(0) => "其他",
            _ => return,
        };
        let original = super::super::string(&r["name"]);
        let title = super::super::string(&r["name_cn"]);
        let expected = r["infobox"]
            .as_str()
            .and_then(|s| COUNT.captures(s))
            .and_then(|c| c[1].parse().ok())
            .filter(|n| *n > 0);
        shows.insert(
            subject,
            Show {
                subject,
                title: if title.is_empty() {
                    original.clone()
                } else {
                    title
                },
                original,
                platform,
                premiere: date(&r["date"]),
                expected,
                episodes: Vec::new(),
                sequels: BTreeSet::new(),
            },
        );
    })?;
    rows(&mut zip, "episode.jsonlines", |r| {
        if r["type"] != 0 {
            return;
        }
        let (Some(subject), Some(id), Some(n)) = (
            number(&r["subject_id"]),
            number(&r["id"]),
            r["sort"].as_f64(),
        ) else {
            return;
        };
        if n.fract() != 0. || !(1.0..=99999.0).contains(&n) {
            return;
        }
        if let Some(show) = shows.get_mut(&subject) {
            show.episodes.push(Episode {
                id,
                number: n as u32,
                air: date(&r["airdate"]),
            });
        }
    })?;
    rows(&mut zip, "subject-relations.jsonlines", |r| {
        let (Some(a), Some(b)) = (number(&r["subject_id"]), number(&r["related_subject_id"]))
        else {
            return;
        };
        let (a, b) = match r["relation_type"].as_i64() {
            Some(3) => (a, b),
            Some(2) => (b, a),
            _ => return,
        };
        if a != b
            && shows.contains_key(&b)
            && let Some(show) = shows.get_mut(&a)
        {
            show.sequels.insert(b);
        }
    })?;
    if !shows.values().any(|s| !s.episodes.is_empty()) {
        return Err("empty catalog");
    }
    for show in shows.values_mut() {
        show.episodes.sort_by_key(|ep| ep.number);
        if show.premiere.is_none() {
            show.premiere = show.episodes.first().and_then(|ep| ep.air.clone());
        }
    }
    Ok(shows.into_values().collect())
}

async fn refresh(pool: &db::Db, fixture: Option<u16>) -> Result<()> {
    let client = Client::builder()
        .user_agent("MyMedia/1")
        .timeout(Duration::from_secs(1200))
        .build()
        .map_err(|_| "http")?;
    // Public raw content does not consume the shared GitHub REST quota.
    // Both sources are pinned to the same repository and archive path.
    let sources = match fixture {
        Some(port) => [
            format!("http://127.0.0.1:{port}/archive/raw/latest.json"),
            format!("http://127.0.0.1:{port}/archive/latest.json"),
        ],
        None => [
            "https://raw.githubusercontent.com/bangumi/Archive/master/aux/latest.json".into(),
            "https://api.github.com/repos/bangumi/Archive/contents/aux/latest.json".into(),
        ],
    };
    let mut manifest = None;
    for source in sources {
        if let Ok(response) = client
            .get(source)
            .header("Accept", "application/vnd.github.raw+json")
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            && let Ok(value) = response.json::<Value>().await
        {
            manifest = Some(value);
            break;
        }
    }
    let manifest = manifest.ok_or("manifest download")?;
    let revision = manifest["name"].as_str().ok_or("archive name")?;
    let digest = manifest["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .ok_or("digest")?;
    let size = manifest["size"]
        .as_u64()
        .filter(|n| (1..=2_000_000_000).contains(n))
        .ok_or("archive size")?;
    if !revision.starts_with("dump-")
        || !revision.ends_with(".zip")
        || !revision
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        || digest.len() != 64
    {
        return Err("invalid archive name or hash");
    }
    let old = sql_query("SELECT coalesce((SELECT revision FROM mymedia.anime_archive),'') data")
        .get_result::<TextRow>(&mut db::connection(pool).await.map_err(|_| "db")?)
        .await
        .map_err(|_| "revision")?;
    if old.data.as_str() >= revision {
        tracing::info!(revision, "番剧季度目录已核对，无需下载归档");
        return Ok(());
    }
    let base = fixture
        .map(|p| format!("http://127.0.0.1:{p}/archive"))
        .unwrap_or_else(|| "https://github.com/bangumi/Archive/releases/download/archive".into());
    let mut res = client
        .get(format!("{base}/{revision}"))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "download")?;
    let file = tempfile::tempfile_in(db::data()).map_err(|_| "temporary file")?;
    let mut file = tokio::fs::File::from_std(file);
    let mut hash = Sha256::new();
    let mut total = 0;
    while let Some(part) = res.chunk().await.map_err(|_| "interrupted")? {
        total += part.len() as u64;
        if total > size {
            return Err("oversized archive");
        }
        hash.update(&part);
        file.write_all(&part).await.map_err(|_| "write")?;
    }
    if total != size
        || !digest.is_ascii()
        || hash
            .finalize()
            .iter()
            .enumerate()
            .any(|(i, b)| u8::from_str_radix(&digest[i * 2..i * 2 + 2], 16) != Ok(*b))
    {
        return Err("archive checksum");
    }
    file.flush().await.map_err(|_| "flush")?;
    let file = file.into_std().await;
    let shows = tokio::task::spawn_blocking(move || parse(file))
        .await
        .map_err(|_| "parser")??;
    let mut c = db::connection(pool).await.map_err(|_| "db")?;
    c.transaction::<_,diesel::result::Error,_>(async |c|{
        let n=sql_query("INSERT INTO mymedia.anime_archive AS old(revision) VALUES($1)
          ON CONFLICT(singleton) DO UPDATE SET revision=excluded.revision,synced_at=now() WHERE old.revision<excluded.revision")
          .bind::<Text,_>(revision).execute(c).await?;
        if n==0{return Ok(())}
        c.batch_execute("DELETE FROM mymedia.anime_catalog").await?;
        for batch in shows.chunks(500){
            sql_query("INSERT INTO mymedia.anime_catalog SELECT * FROM jsonb_populate_recordset(NULL::mymedia.anime_catalog,$1::jsonb)")
                .bind::<Text,_>(serde_json::to_string(batch).map_err(|_|diesel::result::Error::RollbackTransaction)?).execute(c).await?;
        }
        // The guide may already exist when the first archive arrives. Revisit unresolved episodes
        // with a matching premiere, without disturbing held jobs, manual links or retry budgets.
        c.batch_execute("UPDATE mymedia.catalog c SET refresh_at=now()
            FROM mymedia.library l WHERE c.library_id=l.id AND l.kind='anime' AND NOT l.retired
            AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
            AND c.provider='tmdb' AND c.fields->>'_automatic'='true'
            AND c.season<>'' AND c.season<>'0' AND c.episode<>''
            AND c.claim IS NULL AND c.refresh_hold IS NULL AND c.refresh_failures=0
            AND c.refresh_at>now() AND cardinality(c.locked)=0
            AND NOT mymedia.complete_episode(c.fields)
            AND coalesce(c.fields->>'groupId','')='' AND coalesce(c.fields->>'bangumiId','')=''
            AND EXISTS(SELECT FROM mymedia.guide g CROSS JOIN LATERAL jsonb_array_elements(g.entries) e
                JOIN mymedia.anime_catalog a ON a.premiere=(e->>'air')::date
                WHERE g.provider='tmdb' AND g.external_id=c.external_id AND g.mapping='' AND g.language=l.language
                AND e->>'season'=c.season AND e->>'episode'='1')").await?;
        Ok(())
    }).await.map_err(|_|"archive transaction")
}

pub(crate) async fn monitor(database: Arc<Database>) {
    if ["MYMEDIA_ANIME_SYNC", "MYMEDIA_ANIME_CATALOG"]
        .iter()
        .any(|k| std::env::var(k).as_deref() == Ok("0"))
    {
        return;
    }
    #[cfg(debug_assertions)]
    let fixture = std::env::var("MYMEDIA_MAPPING_FIXTURE_PORT")
        .ok()
        .and_then(|p| p.parse().ok());
    #[cfg(not(debug_assertions))]
    let fixture = None;
    loop {
        let mut delay = 15;
        if let Ok(pool)=database.ready().await
           && let Ok(mut c)=db::connection(pool).await
           && let Ok(row)=sql_query("SELECT EXISTS(SELECT FROM mymedia.library WHERE NOT retired AND kind='anime')::text data").get_result::<TextRow>(&mut c).await {
            drop(c);
            if row.data=="true" {
                delay=match refresh(pool,fixture).await{Ok(())=>86400,Err(reason)=>{tracing::warn!(reason,"番剧季度目录更新失败，保留上次数据");3600}};
            }
        }
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
}
