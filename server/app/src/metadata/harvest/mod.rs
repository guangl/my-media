use super::{Data, string, valid_id};
use crate::{
    db::{self, Db, Result, invalid, offline},
    playback,
    shelf::uuid,
};
use collect::{Collector, Identifier, localization::normalize_languages};
use diesel::{
    OptionalExtension, sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
pub(crate) use export::archive;
use providers::media::{MediaKind, MediaProvider};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path, sync::LazyLock, time::Duration};

use tokio::sync::Mutex;

mod ai;
mod apply;
pub(super) mod automatic;
mod collect;
mod diagnostics;
mod export;
mod folder;
pub(super) mod providers;
mod ratings;
#[cfg(test)]
mod tests;

const CAST_FIELDS: [&str; 5] = ["cast", "voice_actors", "actresses", "actors", "other_cast"];

static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent("MyMedia/0.1 (home media library)")
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
});

#[derive(Deserialize, Serialize)]
struct Target {
    id: String,
    revision: String,
}
#[derive(Deserialize, Serialize)]
struct Item {
    kind: MediaKind,
    query: String,
    #[serde(default)]
    year: Option<u16>,
    #[serde(default)]
    provider: Option<MediaProvider>,
    #[serde(default)]
    external: String,
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    targets: Vec<Target>,
    #[serde(default)]
    source_files: Vec<String>,
    #[serde(default)]
    ai: bool,
    #[serde(default)]
    export: Option<export::OutputOptions>,
}
impl Item {
    fn check(&mut self) -> Result<()> {
        self.languages =
            normalize_languages(std::mem::take(&mut self.languages)).map_err(|e| invalid(&e))?;
        self.query = self.query.trim().to_owned();
        if self.query.is_empty()
            || self.query.chars().count() > 160
            || self.query.contains('\0')
            || self.targets.len() > 500
            || self
                .targets
                .iter()
                .any(|t| !uuid(&t.id) || t.revision.parse::<i64>().is_err())
            || self.year.is_some_and(|y| !(1000..=9999).contains(&y))
        {
            return Err(invalid("请核对作品名称、年份和所选条目"));
        }
        if self.source_files.len() > 30000
            || self
                .source_files
                .iter()
                .any(|path| path.contains('\0') || path.len() > 4096)
        {
            return Err(invalid("文件列表无效"));
        }
        if let Some(options) = &self.export {
            options.validate()?;
        }
        if self.ai && ai::Ai::from_environment().is_none() {
            return Err(invalid("请先配置 AI 地址和模型"));
        }
        if self.kind != MediaKind::Av && self.external.is_empty() {
            let (title, year) = folder::split_search_year(&self.query);
            self.year = self.year.or(year);
            self.query = title.to_owned();
            if let Some((name, id)) = self.query.split_once([':', '：'])
                && let Ok(provider) =
                    serde_json::from_value::<MediaProvider>(json!(name.trim().to_lowercase()))
            {
                self.external = id.trim().to_owned();
                self.provider = Some(provider);
            }
        }
        if self.kind == MediaKind::Av {
            self.query = Identifier::parse(&self.query)
                .map_err(|e| invalid(&e))?
                .formatted;
            if self.provider.is_some() || !self.external.is_empty() {
                return Err(invalid("番号按来源优先级采集"));
            }
        } else if !self.external.is_empty()
            && !self
                .provider
                .is_some_and(|p| valid_id(p.code(), &self.external))
        {
            return Err(invalid("来源和外部 ID 不匹配"));
        }
        Ok(())
    }
}

async fn query(pool: &Db, sql: &str, v: &Value) -> Result<Value> {
    let row = sql_query(sql)
        .bind::<Text, _>(v.to_string())
        .get_result::<Data>(&mut db::connection(pool).await?)
        .await
        .optional()
        .map_err(offline)?
        .ok_or_else(|| invalid("未找到记录或条目已变化"))?;
    serde_json::from_str(&row.data).map_err(offline)
}

async fn collector(pool: &Db, targets: Vec<String>) -> Result<Collector> {
    let row = sql_query(
        "SELECT coalesce(json_object_agg(provider,secret),'{}')::text data
        FROM mymedia.services WHERE provider IN ('tmdb','bangumi')",
    )
    .get_result::<Data>(&mut db::connection(pool).await?)
    .await
    .map_err(offline)?;
    let mut keys: Value = serde_json::from_str(&row.data).map_err(offline)?;
    for provider in ["tmdb", "bangumi"] {
        if let Some(key) = crate::services::managed_key(provider) {
            keys[provider] = Value::String(key);
        }
    }
    #[cfg(debug_assertions)]
    let keys = if fixture_port().is_some() {
        json!({"tmdb":"fixture","bangumi":"fixture"})
    } else {
        keys
    };
    Ok(Collector::new(
        CLIENT.clone(),
        &string(&keys["tmdb"]),
        &string(&keys["bangumi"]),
        targets,
    ))
}
#[cfg(debug_assertions)]
fn fixture_port() -> Option<u16> {
    std::env::var("MYMEDIA_FIXTURE_PORT").ok()?.parse().ok()
}

pub(crate) async fn command(pool: &Db, mut v: Value) -> Result<Value> {
    let library = string(&v["library"]);
    if !uuid(&library) {
        return Err(invalid("请选择媒体库"));
    }
    let action = string(&v["action"]);
    match action.as_str() {
        "library" => query(pool, include_str!("library.sql"), &v).await,
        "preview" => {
            let paths = serde_json::from_value(v["paths"].take())
                .map_err(|_| invalid("请提供相对文件路径"))?;
            let preview = tokio::task::spawn_blocking(move || folder::preview_folder(paths))
                .await
                .map_err(offline)?
                .map_err(|e| invalid(&e))?;
            Ok(json!(preview))
        }
        "settings" => Ok(json!({
            "ai": ai::Ai::from_environment().is_some(),
            "translation": collect::localization::configured()
        })),
        "submit" => submit(pool, library, v).await,
        "list" => query(pool, include_str!("list.sql"), &v).await,
        "detail" => query(pool, DETAIL, &v).await,
        "pause" | "resume" | "cancel" | "retry" => {
            query(pool, include_str!("action.sql"), &v).await
        }
        "correct" => {
            let provider: MediaProvider =
                serde_json::from_value(v["provider"].clone()).map_err(|_| invalid("请选择来源"))?;
            if !valid_id(provider.code(), &string(&v["external"])) {
                return Err(invalid("外部 ID 无效"));
            }
            query(pool, include_str!("correct.sql"), &v).await
        }
        "apply" => apply::save(pool, &v).await,
        "validate" => {
            let provider =
                serde_json::from_value(v["provider"].clone()).map_err(|_| invalid("请选择来源"))?;
            collector(pool, vec!["zh-CN".into()])
                .await?
                .validate(provider)
                .await
                .map_err(|e| invalid(&e))?;
            Ok(json!({"ok":true}))
        }
        "search" => {
            let mut item: Item =
                serde_json::from_value(v["item"].take()).map_err(|_| invalid("检索条件无效"))?;
            item.check()?;
            let _permit = super::source::NETWORK
                .try_acquire()
                .map_err(|_| invalid("来源繁忙，请稍后重试"))?;
            let mut hits = collector(pool, item.languages)
                .await?
                .gather_candidates(item.kind, &item.query, item.provider)
                .await
                .map_err(|e| invalid(&e))?;
            hits.candidates
                .retain(|hit| item.year.is_none_or(|year| hit.year == Some(year)));
            Ok(json!(hits))
        }
        _ => Err(invalid("采集操作无效")),
    }
}

const DETAIL: &str = "SELECT record::text data FROM mymedia.harvest
 WHERE id=($1::jsonb->>'id')::uuid AND library=($1::jsonb->>'library')::uuid AND status='done'";

fn unique(hits: &[providers::media::Candidate], query: &str, year: Option<u16>) -> Option<usize> {
    let q = query.to_lowercase();
    let mut matches = hits.iter().enumerate().filter(|(_, h)| {
        year.is_none_or(|y| h.year == Some(y))
            && (h.title.to_lowercase() == q
                || h.match_titles.iter().any(|t| t.to_lowercase() == q)
                || (h.provider == MediaProvider::Wikidata && h.id.to_lowercase() == q))
    });
    let (i, _) = matches.next()?;
    matches.next().is_none().then_some(i)
}

async fn run(pool: &Db, request: Value) -> std::result::Result<Value, String> {
    let item: Item = serde_json::from_value(request).map_err(|_| "无效任务")?;
    let engine = collector(pool, item.languages.clone())
        .await
        .map_err(|_| "无法读取来源配置")?;
    let mut identity = Value::Null;
    let result = if item.kind == MediaKind::Av {
        engine.gather_av(&item.query).await?
    } else {
        let (provider, id) = if let Some(p) = item.provider
            && !item.external.is_empty()
        {
            (p, item.external)
        } else {
            let mut hits = engine
                .gather_candidates(item.kind, &item.query, item.provider)
                .await?;
            hits.candidates
                .retain(|h| item.provider.is_none_or(|p| p == h.provider));
            if hits.candidates.is_empty() && !hits.notes.is_empty() {
                return Err(hits.notes.join(" "));
            }
            let mut choice = unique(&hits.candidates, &item.query, item.year);
            if choice.is_none()
                && item.ai
                && let Some(ai) = ai::Ai::from_environment()
            {
                match ai
                    .suggest(&CLIENT, item.kind, &item.query, item.year, &hits.candidates)
                    .await
                {
                    Ok(suggestion) if suggestion.confident && suggestion.index.is_some() => {
                        choice = suggestion.index.filter(|i| {
                            item.year
                                .is_none_or(|year| hits.candidates[*i].year == Some(year))
                        });
                    }
                    Ok(suggestion) => {
                        if let Some(title) = suggestion.search_title
                            && title != item.query
                        {
                            let mut revised = engine
                                .gather_candidates(item.kind, &title, item.provider)
                                .await?;
                            revised
                                .candidates
                                .retain(|h| item.provider.is_none_or(|p| p == h.provider));
                            if !revised.candidates.is_empty() {
                                choice = unique(&revised.candidates, &title, item.year);
                                hits = revised;
                            }
                        }
                    }
                    Err(error) => hits.notes.push(error),
                }
            }
            let Some(hit) = choice.and_then(|i| hits.candidates.get(i)) else {
                return Ok(
                    json!({"status":"review","candidates":hits.candidates,"note":format!("请确认匹配。{}",hits.notes.join(" "))}),
                );
            };
            (hit.provider, hit.id.clone())
        };
        identity = json!({"provider":provider,"id":id});
        engine.gather_media(item.kind, provider, &id).await?
    };
    let note = result.record["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(format!(
                "{}：{}",
                s["provider"].as_str()?,
                s["note"].as_str()?
            ))
        })
        .collect::<Vec<_>>()
        .join(" ");
    if !result.has_fields() {
        return Err(if note.is_empty() {
            "未取得有效资料，请检查来源、凭据和作品编号".into()
        } else {
            note
        });
    }
    let mut record = result.record;
    ratings::add(&mut record).await;
    record["identity"] = identity;
    record["source_files"] = json!(item.source_files);
    if record.to_string().len() > 24 * 1024 * 1024 {
        return Err("单条资料超过 24 MiB".into());
    }
    Ok(json!({"status":"done","record":record,"note":note}))
}

pub(in crate::metadata) async fn step(pool: &Db, gate: &Mutex<()>) -> Result<bool> {
    let guard = gate.lock().await;
    let row = sql_query(include_str!("claim.sql"))
        .bind::<Bool, _>(playback::active())
        .get_result::<Data>(&mut db::connection(pool).await?)
        .await
        .optional()
        .map_err(offline)?;
    drop(guard);
    let Some(row) = row else { return Ok(false) };
    let mut job: Value = serde_json::from_str(&row.data).map_err(offline)?;
    if job["output"] == "pending" {
        let saved = tokio::time::timeout(Duration::from_secs(100), export::save(pool, &job)).await;
        let path = match saved {
            Ok(Ok(path)) => path,
            _ => "failed".to_owned(),
        };
        sql_query(
            "UPDATE mymedia.harvest SET output=$3,claim=NULL WHERE id=$1::uuid AND claim=$2::uuid",
        )
        .bind::<Text, _>(string(&job["id"]))
        .bind::<Text, _>(string(&job["claim"]))
        .bind::<Text, _>(path)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        return Ok(true);
    }
    let mut output = match tokio::time::timeout(
        Duration::from_secs(100),
        run(pool, job["request"].take()),
    )
    .await
    {
        Ok(Ok(data)) => data,
        Ok(Err(note)) => json!({"status":"failed","note":note}),
        Err(_) => json!({"status":"failed","note":"采集超时"}),
    };
    output["id"] = job["id"].take();
    output["claim"] = job["claim"].take();
    sql_query(include_str!("finish.sql"))
        .bind::<Text, _>(output.to_string())
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
    Ok(true)
}

async fn submit(pool: &Db, library: String, mut v: Value) -> Result<Value> {
    let mut items: Vec<Item> =
        serde_json::from_value(v["items"].take()).map_err(|_| invalid("提交格式无效"))?;
    if items.is_empty() || items.len() > 2000 {
        return Err(invalid("每批提交 1 至 2000 部作品"));
    }
    for item in &mut items {
        item.check()?;
    }
    let input = json!({"library":library,"items":items});
    let mut conn = db::connection(pool).await?;
    conn.transaction::<_, diesel::result::Error, _>(async |c| {
        let row = sql_query(include_str!("submit.sql"))
            .bind::<Text, _>(input.to_string())
            .get_result::<Data>(c)
            .await?;
        let result: Value = serde_json::from_str(&row.data)
            .map_err(|_| diesel::result::Error::RollbackTransaction)?;
        if result["count"] != items.len() {
            return Err(diesel::result::Error::RollbackTransaction);
        }
        Ok(result)
    })
    .await
    .map_err(|_| invalid("提交失败，请重新选择最新条目"))
}

// Keep private paths and filenames out of all provider requests.
pub(crate) fn private_intake_stem(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    Some(match private_code(path) {
        Some(code) if matches!(folder::private_number(stem), Ok(None)) => format!("{code} {stem}"),
        _ => private_flat_stem(stem).to_owned(),
    })
}

pub(crate) fn private_flat_stem(stem: &str) -> &str {
    static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        let quality = r"[48]k|(?:4320|2160|1440|1080|720|576|480)p";
        let date = r"(?:19|20)[0-9]{2}(?:[-.]?(?:0[1-9]|1[0-2])[-.]?(?:0[1-9]|[12][0-9]|3[01]))?";
        let tag = format!("(?:{quality}|{date})");
        Regex::new(&format!(
            r"(?i)(?:[-_. ]+{tag}|[-_. ]*(?:\[(?:{tag}|tmdbid=[0-9]+)\]|\({tag}\)))$"
        ))
        .unwrap()
    });
    let mut cleaned = folder::without_site(stem).trim_start_matches('@');
    while let Some(found) = SUFFIX.find(cleaned) {
        cleaned = &cleaned[..found.start()];
    }
    if matches!(folder::private_number(cleaned), Ok(Some(_))) {
        cleaned
    } else {
        stem
    }
}

fn private_code(path: &Path) -> Option<String> {
    folder::private_number(path.file_stem()?.to_str()?)
        .ok()?
        .or_else(|| folder::private_number(path.parent()?.file_name()?.to_str()?).ok()?)
}

pub(crate) fn private_organized_stem(stem: &str) -> &str {
    let cleaned = folder::without_site(stem);
    if cleaned != stem && matches!(folder::private_number(cleaned), Ok(Some(_))) {
        cleaned
    } else {
        stem
    }
}

// Wide jackets contain front and back. Measure the usable front, not the full spread.
fn front_width(width: usize, height: usize) -> usize {
    if width > height { width / 2 } else { width }
}

fn jacket_url(number: &str) -> Option<String> {
    let (prefix, n) = number.split_once('-')?;
    if prefix.is_empty()
        || n.is_empty()
        || !prefix.chars().all(|c| c.is_ascii_alphabetic())
        || !n.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let id = format!("{}{n:0>5}", prefix.to_ascii_lowercase());
    Some(format!(
        "https://pics.dmm.co.jp/digital/video/{id}/{id}pl.jpg"
    ))
}

async fn private_poster(address: &str) -> Option<(usize, Vec<u8>)> {
    let url = reqwest::Url::parse(address).ok()?;
    if url.scheme() != "https"
        || !matches!(url.host_str()?, "pics.dmm.co.jp" | "www.javdatabase.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
    {
        return None;
    }
    #[cfg(debug_assertions)]
    let url = match fixture_port() {
        Some(port) => {
            reqwest::Url::parse(&format!("http://127.0.0.1:{port}/images{}", url.path())).ok()?
        }
        None => url,
    };
    let mut response = CLIENT.get(url).send().await.ok()?;
    const LIMIT: u64 = 8 * 1024 * 1024;
    if !response.status().is_success() || response.content_length().unwrap_or(0) > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > LIMIT as usize {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let dimensions = imagesize::blob_size(&bytes).ok()?;
    Some((front_width(dimensions.width, dimensions.height), bytes))
}

fn private_summary(
    language: &str,
    translated: Option<&str>,
    fields: &Value,
    old: &Value,
) -> Option<String> {
    let previous = string(&old["summary"]);
    let raw = string(&fields["description"]);
    if language.starts_with("zh")
        && let Some(text) = [translated.unwrap_or_default(), &previous, &raw]
            .into_iter()
            .find(|s| super::chinese_text(s))
    {
        return Some(text.to_owned());
    }
    [
        string(&fields["description_original"]),
        string(&fields["description_ja"]),
        raw,
        previous,
    ]
    .into_iter()
    .find(|s| super::japanese(s) || super::chinese_text(s))
}

pub(super) async fn private_movie(
    path: &str,
    claim: &str,
    old: &Value,
    language: &str,
) -> Result<Option<(String, String, Value)>> {
    let Some(number) = private_code(Path::new(path)) else {
        return Ok(None);
    };
    let code = Identifier::parse(&number).map_err(|_| invalid("番号格式无效"))?;
    let sources = providers::av::collect(&CLIENT, &code).await;
    let localized_summary = sources.iter().find_map(|s| {
        s.data["chinese_metadata"]["description"]
            .as_str()
            .filter(|s| super::chinese_text(s))
            .map(str::to_owned)
    });
    let localized = sources.iter().find_map(|s| {
        s.data["chinese_metadata"]["title"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    });
    let result = collect::make_lookup(MediaKind::Av, &code.formatted, None, sources)
        .map_err(|_| invalid("番号资料解析失败"))?;
    let mut data = apply::patch(&result.record, "", "");
    let fields = &result.record["fields"];
    if let Some(original) = [
        &fields["title_original"],
        &fields["title_ja"],
        &old["original"],
    ]
    .into_iter()
    .map(string)
    .find(|s| !s.is_empty())
    {
        data["original"] = json!(original);
        data["title"] = json!(original);
    }
    if let Some(title) = localized.filter(|_| language.starts_with("zh")) {
        data["title"] = json!(title);
    }
    if language.starts_with("zh") || language.starts_with("ja") {
        let summary = private_summary(language, localized_summary.as_deref(), fields, old);
        data["summary"] = json!(summary);
    }
    let previous = string(&old["poster"]);
    let mut poster = None;
    let mut preview = None;
    let (w, h) = crate::poster::cover_size(&previous).await;
    let mut best = front_width(w, h);
    let mut seen = HashSet::new();
    for address in [
        string(&data["poster"]),
        jacket_url(&number).unwrap_or_default(),
        string(&fields["poster_url"]),
        previous.clone(),
    ] {
        if address.is_empty() || !seen.insert(address.clone()) {
            continue;
        }
        let Some((width, bytes)) = private_poster(&address).await else {
            continue;
        };
        if (h > w && w >= 320) || width < best {
            continue;
        }
        if width >= 320 {
            poster = crate::poster::import_cover(bytes, claim).await;
            if poster.is_some() {
                break;
            }
        } else if width > best {
            best = width;
            preview = Some(bytes);
        }
    }
    if poster.is_none()
        && !crate::poster::is_poster(&previous)
        && let Some(bytes) = preview
    {
        poster = crate::poster::import_cover(bytes, claim).await;
    }
    data["poster"] = json!(poster);
    if string(&data["title"]).is_empty()
        && string(&data["summary"]).is_empty()
        && string(&data["actors"]).is_empty()
    {
        return Err(invalid("番号来源暂无有效资料"));
    }
    Ok(Some(("av".into(), number, data)))
}
