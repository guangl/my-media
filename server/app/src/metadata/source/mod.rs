use super::string;
use crate::cache::candidates::Cache;
use crate::db::TextRow;
use crate::db::{self, Result, invalid, offline};
use crate::metadata::harvest::providers::media::tvmaze::plain_summary;
use crate::mymedia::v1::Candidate;
use crate::providers::{tmdb_auth, valid_id};
use connectrpc::ConnectError;
use diesel::sql_query;
use diesel::sql_types::Text;
use diesel_async::RunQueryDsl;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde_json::{Value, json};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

mod characters;
mod collection;
mod collector;
mod detail;
mod guide;
mod people;
mod relations;
mod shared;
mod wikidata;
mod wikipedia;

const WIKIDATA: &str = "https://www.wikidata.org";

static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent("MyMedia/0.1 (home media library)")
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
});
pub(super) static NETWORK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
#[derive(Clone)]
pub(super) struct Source {
    pub(super) name: String,
    pub(super) cache: Option<(db::Db, bool)>,
    pub(super) batch: Option<(String, Instant)>,
    base: String,
    key: String,
    lang: String,
    kind: String,
}

fn fail() -> ConnectError {
    ConnectError::failed_precondition("来源资料不完整或与请求不符")
}

fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| string(&v[*k]))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn tmdb_image(value: &Value) -> String {
    value
        .as_str()
        .filter(|k| k.starts_with('/'))
        .map(|s| format!("https://image.tmdb.org/t/p/w500{s}"))
        .unwrap_or_default()
}

pub(super) async fn cover_bytes(url: &str) -> Option<Vec<u8>> {
    #[cfg(debug_assertions)]
    if let Some(path) = url.strip_prefix("https://image.tmdb.org/t/p/")
        && let Some(port) = std::env::var("MYMEDIA_FIXTURE_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
    {
        return fetch_bytes(HTTP.get(format!("http://127.0.0.1:{port}/images/{path}")))
            .await
            .ok();
    }
    fetch_bytes(HTTP.get(url)).await.ok()
}

async fn fetch(request: RequestBuilder) -> Result<Value> {
    serde_json::from_slice(&fetch_bytes(request).await?)
        .map_err(|_| ConnectError::data_loss("来源返回的 JSON 无法解析"))
}

fn request_error(error: reqwest::Error) -> ConnectError {
    let result = if error.is_timeout() {
        ConnectError::deadline_exceeded("元数据来源响应超时")
    } else if let Some(status) = error.status() {
        let code = status.as_u16();
        let reason = match code {
            401 | 403 => "访问被拒绝，请检查凭据或权限",
            404 => return ConnectError::not_found("未找到资料，请核对来源编号（HTTP 404）"),
            429 => "请求过于频繁，请稍后重试",
            500..=599 => "来源服务异常",
            _ => "来源拒绝请求",
        };
        ConnectError::unavailable(format!("{reason}（HTTP {code}）"))
    } else {
        ConnectError::unavailable("无法连接来源或读取响应")
    };
    // Preserve a typed cause for retry decisions without changing the RPC
    // status contract or retaining a URL containing credentials or search text.
    result.with_source(error.without_url())
}

async fn fetch_bytes(request: RequestBuilder) -> Result<Vec<u8>> {
    let _permit = NETWORK.acquire().await.map_err(offline)?;
    let response = request.send().await.map_err(request_error)?;
    if (response.status().is_server_error() || response.status() == StatusCode::UNAUTHORIZED)
        && response
            .headers()
            .contains_key(reqwest::header::RETRY_AFTER)
    {
        return Err(ConnectError::unavailable(format!(
            "来源要求稍后重试（HTTP {}）",
            response.status().as_u16()
        )));
    }
    let mut res = response.error_for_status().map_err(request_error)?;
    let mut buf = vec![];
    while let Some(part) = res.chunk().await.map_err(request_error)? {
        if buf.len() + part.len() > 8 * 1024 * 1024 {
            return Err(fail());
        }
        buf.extend_from_slice(&part);
    }
    Ok(buf)
}

impl Source {
    pub(in crate::metadata) fn transient(error: &ConnectError) -> bool {
        error.source_arc().is_some_and(|cause| {
            cause.downcast_ref::<reqwest::Error>().is_some_and(|e| {
                e.is_timeout()
                    || e.is_connect()
                    || e.is_body()
                    || e.is_request() && e.status().is_none()
                    || e.status().is_some_and(|status| status.is_server_error())
            })
        })
    }

    pub(super) async fn find_episode(&self, tvdb: u32) -> Result<Value> {
        self.shared(
            self.get(&format!("/find/{tvdb}"))
                .query(&[("external_source", "tvdb_id")]),
        )
        .await
        .map(|v| (*v).clone())
    }

    // Bangumi accepts public episode reads without an account. A stale optional
    // token can make the very same request fail. Give public reads their own
    // cache key and never retry a permission denial or a rate limit this way.
    async fn episode_document(&self, suffix: &str, timeout: Duration) -> Result<Arc<Value>> {
        let path = format!("/episodes{suffix}");
        let started = Instant::now();
        let result = self.shared(self.get(&path).timeout(timeout)).await;
        if self.name == "bangumi"
            && !self.key.is_empty()
            && let Err(error) = &result
            && error.source_arc().is_some_and(|cause| {
                cause
                    .downcast_ref::<reqwest::Error>()
                    .and_then(reqwest::Error::status)
                    == Some(StatusCode::UNAUTHORIZED)
            })
            && let Some(remaining) = timeout.checked_sub(started.elapsed())
        {
            let public = Self {
                key: String::new(),
                ..self.clone()
            };
            return public.shared(public.get(&path).timeout(remaining)).await;
        }
        result
    }

    pub(super) async fn linked_episode(
        &self,
        subject: u32,
        episode: u32,
        air: chrono::NaiveDate,
        verified_number: Option<u32>,
    ) -> Result<Value> {
        // Bound the wait even when a previous caller's shared request failed.
        if self.batch.is_some()
            && verified_number.is_none_or(|n| n <= 100)
            && let Ok(Ok(page)) = tokio::time::timeout(
                Duration::from_secs(13),
                self.episode_document(
                    &format!("?subject_id={subject}&type=0&limit=100&offset=0"),
                    Duration::from_secs(12),
                ),
            )
            .await
            && let Some(ep) = listed_link(&page, subject, episode)
            && matches_broadcast(ep, subject, episode, air, verified_number)
        {
            return Ok(ep.clone());
        }
        let ep = self
            .episode_document(&format!("/{episode}"), Duration::from_secs(15))
            .await?;
        if !matches_broadcast(&ep, subject, episode, air, verified_number) {
            return Err(ConnectError::failed_precondition(
                "条目、分集或播出日期与映射不符",
            ));
        }
        Ok((*ep).clone())
    }

    pub(super) async fn load(pool: &db::Db, name: &str, lang: &str, kind: String) -> Result<Self> {
        let base = match name {
            "tmdb" => "https://api.themoviedb.org/3",
            "bangumi" => "https://api.bgm.tv/v0",
            "tvmaze" => "https://api.tvmaze.com",
            "wikidata" => WIKIDATA,
            _ => return Err(invalid("请选择在线来源")),
        };
        let key = sql_query(
            "SELECT COALESCE((SELECT secret FROM mymedia.services WHERE provider=$1),'') AS data",
        )
        .bind::<Text, _>(name)
        .get_result::<TextRow>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .data;
        let key = crate::services::managed_key(name).unwrap_or(key);
        if name == "tmdb" && key.is_empty() {
            return Err(invalid("请先保存 TMDB API Key 或读取令牌"));
        }
        Ok(Self::configured(pool, name, lang, kind, base, key))
    }

    fn configured(
        pool: &db::Db,
        name: &str,
        lang: &str,
        kind: String,
        base: &str,
        key: String,
    ) -> Self {
        let source = Self {
            name: name.into(),
            cache: Some((pool.clone(), false)),
            batch: None,
            base: base.into(),
            key,
            lang: lang.into(),
            kind,
        };
        // Only debug builds accept a loopback fixture, without production credentials.
        #[cfg(debug_assertions)]
        if let Ok(port) = std::env::var("MYMEDIA_FIXTURE_PORT")
            && let Ok(p) = port.parse::<u16>()
        {
            return Self {
                base: format!("http://127.0.0.1:{p}/{name}"),
                key: String::new(),
                ..source
            };
        }
        source
    }

    fn get(&self, path: &str) -> RequestBuilder {
        let mut req = HTTP.get(format!("{}{path}", self.base));
        if self.name == "tmdb" {
            return tmdb_auth(req.query(&[("language", &self.lang)]), &self.key);
        }
        if !self.key.is_empty() && self.name == "bangumi" {
            req = req.bearer_auth(&self.key)
        }
        req
    }

    fn candidate(&self, v: &Value) -> Candidate {
        let mut c = Candidate {
            external_id: string(&v["id"]),
            media_type: self.kind.clone(),
            title: first(v, &["title", "name", "label"]),
            original: first(v, &["original_title", "original_name"]),
            summary: first(v, &["overview", "summary", "description"]),
            year: first(v, &["release_date", "first_air_date", "date", "premiered"])
                .chars()
                .take(4)
                .collect(),
            poster: tmdb_image(&v["poster_path"]),
            ..Default::default()
        };
        if self.name == "bangumi" {
            c.original = string(&v["name"]);
            c.title = if self.lang.starts_with("zh") {
                first(v, &["name_cn", "name"])
            } else {
                first(v, &["name", "name_cn"])
            };
            c.poster = first(&v["images"], &["common", "large"]);
        }
        if self.name == "tvmaze" {
            c.poster = string(&v["image"]["medium"]);
            c.summary = plain_summary(&c.summary);
        }
        c
    }

    pub(super) async fn lookup(
        &self,
        pool: &db::Db,
        title: &str,
        year: &str,
        series: bool,
    ) -> Result<Vec<Candidate>> {
        let mut cache = Cache::open(
            pool,
            &[
                &self.name,
                &self.base,
                &self.key,
                &self.lang,
                &self.kind,
                title,
                year,
                if series { "series" } else { "" },
            ],
        )
        .await;
        if let Some(cache) = cache.as_mut()
            && let Some(rows) = cache.read().await
        {
            return Ok(rows);
        }
        let mut rows = self.candidates(title, year, false).await?;
        if series
            && self.name == "tvmaze"
            && rows.is_empty()
            && let Some(work) = self.localized_series(pool, title, year).await?
        {
            rows.push(work.candidate);
        }
        if let Some(cache) = cache {
            cache.fill(&rows).await;
        }
        Ok(rows)
    }

    pub(super) async fn candidates(
        &self,
        title: &str,
        year: &str,
        anime: bool,
    ) -> Result<Vec<Candidate>> {
        let (req, key) = match self.name.as_str() {
            "tmdb" => {
                let mut q = self
                    .get(&format!("/search/{}", self.kind))
                    .query(&[("query", title)]);
                if !year.is_empty() {
                    q = q.query(&[(
                        if self.kind == "movie" {
                            "year"
                        } else {
                            "first_air_date_year"
                        },
                        year,
                    )])
                }
                (q, "results")
            }
            "bangumi" => {
                let types = if anime { vec![2] } else { vec![2, 6] };
                let mut q = HTTP
                    .post(format!("{}/search/subjects?limit=12", self.base))
                    .json(&json!({"keyword":title,"filter":{"type":types}}));
                if !self.key.is_empty() {
                    q = q.bearer_auth(&self.key)
                }
                (q, "data")
            }
            "tvmaze" => (self.get("/search/shows").query(&[("q", title)]), ""),
            _ => (
                self.get("/w/api.php").query(&[
                    ("action", "wbsearchentities"),
                    ("format", "json"),
                    ("language", self.lang.split('-').next().unwrap_or("zh")),
                    ("search", title),
                ]),
                "search",
            ),
        };
        let v = self.shared(req).await?;
        let list = if key.is_empty() { v.as_ref() } else { &v[key] };
        Ok(list
            .as_array()
            .ok_or_else(fail)?
            .iter()
            // A live-action namesake can have a single episode numbered 1.
            .filter(|i| !anime || self.name != "bangumi" || i["type"] == 2)
            .take(20)
            .map(|i| self.candidate(if self.name == "tvmaze" { &i["show"] } else { i }))
            .filter(|c| {
                valid_id(&self.name, &c.external_id)
                    && (year.is_empty() || c.year.is_empty() || c.year == year)
            })
            .collect())
    }
}

// Streaming and broadcast releases may be a week apart. A date offset on its
// own never establishes identity. Only independently confirmed regular episodes
// with the same ordinal and both matching Bangumi IDs get the wider window.
pub(super) fn listed_link(page: &Value, subject: u32, episode: u32) -> Option<&Value> {
    let mut rows = page["data"]
        .as_array()?
        .iter()
        .filter(|row| row["id"] == episode);
    let row = rows.next()?;
    (rows.next().is_none()
        && row["subject_id"] == subject
        && row["type"] == 0
        && row["name"].is_string()
        && row["name_cn"].is_string()
        && row["desc"].is_string())
    .then_some(row)
}

pub(super) fn matches_broadcast(
    ep: &Value,
    subject: u32,
    episode: u32,
    air: chrono::NaiveDate,
    verified_number: Option<u32>,
) -> bool {
    if ep["subject_id"] != subject || ep["id"] != episode {
        return false;
    }
    let raw = string(&ep["airdate"]);
    let Ok(day) = chrono::NaiveDate::parse_from_str(
        raw.trim_matches(['\u{200b}', '\u{feff}']).trim(),
        "%Y-%m-%d",
    ) else {
        return false;
    };
    let days = (day - air).num_days().abs();
    days <= 1
        || (days <= 8
            && ep["type"] == 0
            && verified_number.is_some_and(|n| n > 0 && ep["sort"].as_f64() == Some(f64::from(n))))
}
