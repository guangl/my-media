use super::{Data, string, tmdb_auth, valid_id};
use crate::cache::candidates::Cache;
use crate::db::{self, Result, invalid, offline};
use crate::mymedia::v1::Candidate;
use connectrpc::ConnectError;
use diesel::sql_query;
use diesel::sql_types::Text;
use diesel_async::RunQueryDsl;
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

mod characters;
mod collection;
mod collector;
mod guide;
mod people;
mod relations;
mod shared;

static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent("MyMedia/0.1 (home media library)")
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
});
pub(super) static NETWORK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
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

fn names(v: &Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i["name"].as_str().or_else(|| i.as_str()))
        .take(32)
        .collect::<Vec<_>>()
        .join("、")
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
    if error.is_timeout() {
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
    }
}

async fn fetch_bytes(request: RequestBuilder) -> Result<Vec<u8>> {
    let _permit = NETWORK.acquire().await.map_err(offline)?;
    let mut res = request
        .send()
        .await
        .map_err(request_error)?
        .error_for_status()
        .map_err(request_error)?;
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
    pub(super) async fn find_episode(&self, tvdb: u32) -> Result<Value> {
        self.shared(
            self.get(&format!("/find/{tvdb}"))
                .query(&[("external_source", "tvdb_id")]),
        )
        .await
        .map(|v| (*v).clone())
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
                self.shared(
                    self.get(&format!(
                        "/episodes?subject_id={subject}&type=0&limit=100&offset=0"
                    ))
                    .timeout(Duration::from_secs(12)),
                ),
            )
            .await
            && let Some(ep) = listed_link(&page, subject, episode)
            && matches_broadcast(ep, subject, episode, air, verified_number)
        {
            return Ok(ep.clone());
        }
        let ep = self
            .shared(
                self.get(&format!("/episodes/{episode}"))
                    .timeout(Duration::from_secs(15)),
            )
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
            "wikidata" => "https://www.wikidata.org",
            _ => return Err(invalid("请选择在线来源")),
        };
        let key = sql_query(
            "SELECT COALESCE((SELECT secret FROM mymedia.services WHERE provider=$1),'') AS data",
        )
        .bind::<Text, _>(name)
        .get_result::<Data>(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?
        .data;
        let key = crate::services::managed_key(name).unwrap_or(key);
        if name == "tmdb" && key.is_empty() {
            return Err(invalid("请先保存 TMDB API Key 或读取令牌"));
        }
        // Only debug builds accept a loopback fixture, without production credentials.
        #[cfg(debug_assertions)]
        if let Ok(port) = std::env::var("MYMEDIA_FIXTURE_PORT")
            && let Ok(p) = port.parse::<u16>()
        {
            return Ok(Self {
                name: name.into(),
                cache: Some((pool.clone(), false)),
                batch: None,
                base: format!("http://127.0.0.1:{p}/{name}"),
                key: String::new(),
                lang: lang.into(),
                kind,
            });
        }
        Ok(Self {
            name: name.into(),
            cache: Some((pool.clone(), false)),
            batch: None,
            base: base.into(),
            key,
            lang: lang.into(),
            kind,
        })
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
            c.poster = string(&v["image"]["medium"])
        }
        c
    }

    pub(super) async fn lookup(
        &self,
        pool: &db::Db,
        title: &str,
        year: &str,
    ) -> Result<Vec<Candidate>> {
        let Some(mut cache) = Cache::open(
            pool,
            &[
                &self.name, &self.base, &self.key, &self.lang, &self.kind, title, year,
            ],
        )
        .await
        else {
            return self.candidates(title, year, false).await;
        };
        if let Some(rows) = cache.read().await {
            return Ok(rows);
        }
        let rows = self.candidates(title, year, false).await?;
        cache.fill(&rows).await;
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

    pub(super) async fn detail(
        &self,
        id: &str,
        season: &str,
        episode: &str,
        group: &str,
    ) -> Result<Value> {
        if !valid_id(&self.name, id) {
            return Err(fail());
        }
        let path = match self.name.as_str() {
            "tmdb" => format!(
                "/{}/{id}?append_to_response=credits,external_ids,images,translations,alternative_titles,{}&include_image_language=null,en,zh,ja,ko",
                self.kind,
                if self.kind == "movie" {
                    "release_dates"
                } else {
                    "content_ratings"
                }
            ),
            "bangumi" => format!("/subjects/{id}"),
            "tvmaze" => format!("/shows/{id}?embed=cast"),
            _ => format!("/wiki/Special:EntityData/{id}.json"),
        };
        let v = self.shared(self.get(&path)).await?;
        if self.name == "wikidata" {
            let entity = &v["entities"][id];
            let lang = self.lang.split('-').next().unwrap_or("zh");
            return Ok(
                json!({"title":entity["labels"][lang]["value"],"summary":entity["descriptions"][lang]["value"],"wikidata":id,"imdb":entity["claims"]["P345"][0]["mainsnak"]["datavalue"]["value"]}),
            );
        }
        let c = self.candidate(&v);
        if !c.external_id.is_empty() && c.external_id != id {
            return Err(fail());
        }
        let poster = match self.name.as_str() {
            "tmdb" => c.poster.replacen("/t/p/w500/", "/t/p/original/", 1),
            "bangumi" => first(&v["images"], &["large", "common", "medium"]),
            "tvmaze" => first(&v["image"], &["original", "medium"]),
            _ => c.poster,
        };
        let mut fields = json!({"title":c.title,"original":c.original,"date":first(&v,&["release_date","first_air_date","date","premiered"]),"summary":c.summary,"poster":poster,"genres":names(&v["genres"]),"status":v["status"],"ended":first(&v,&["last_air_date","ended"]),"mediaType":self.kind});
        match self.name.as_str() {
            "tmdb" => {
                collector::tmdb_work(&v, &mut fields, &self.lang, self.kind == "movie");
                if self.kind == "movie" && v.get("belongs_to_collection").is_some() {
                    fields["_setId"] = json!(string(&v["belongs_to_collection"]["id"]));
                    fields["_setMovie"] = json!(id);
                }
                fields["rating"] = v["vote_average"].clone();
                fields["votes"] = v["vote_count"].clone();
                fields["tmdbScore"] = fields["rating"].clone();
                fields["tmdbVotes"] = fields["votes"].clone();
                fields["gallery"] = json!(
                    v["images"]["backdrops"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|i| tmdb_image(&i["file_path"]))
                        .filter(|s| !s.is_empty() && s.len() <= 512)
                        .take(12)
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                let category = if self.kind == "movie" {
                    "release_dates"
                } else {
                    "content_ratings"
                };
                let ratings = v[category]["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|row| {
                        let region = string(&row["iso_3166_1"]);
                        let label = if self.kind == "movie" {
                            row["release_dates"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|d| string(&d["certification"]))
                                .find(|s| !s.is_empty())
                                .unwrap_or_default()
                        } else {
                            string(&row["rating"])
                        };
                        (!region.is_empty() && !label.is_empty())
                            .then(|| format!("{region} {label}"))
                    })
                    .take(12)
                    .collect::<Vec<_>>();
                fields["classification"] = json!(ratings.join(" · "));
                fields["_seasons"] = v["seasons"].clone();
                if group.is_empty()
                    && let Ok(n) = season.parse::<u32>()
                    && let Some(row) = v["seasons"]
                        .as_array()
                        .and_then(|rows| rows.iter().find(|s| s["season_number"] == n))
                {
                    fields["seasonPoster"] = json!(tmdb_image(&row["poster_path"]));
                    fields["seasonTitle"] = row["name"].clone();
                }
                let art = super::harvest::providers::media::tmdb::artwork;
                fields["landscape"] = json!(art(&v, "backdrops", &self.lang, true, "w1280"));
                if string(&fields["poster"]).is_empty() {
                    let posters = v["images"]["posters"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|p| p["file_path"].as_str().is_some_and(|s| s.starts_with('/')));
                    if let Some(best) = posters.max_by_key(|p| {
                        (
                            p["iso_639_1"] == self.lang.split('-').next().unwrap_or(""),
                            p["width"].as_u64().unwrap_or(0),
                        )
                    }) {
                        fields["poster"] =
                            json!(tmdb_image(&best["file_path"]).replace("/w500/", "/original/"));
                    } else if !string(&fields["seasonPoster"]).is_empty() {
                        fields["poster"] = fields["seasonPoster"].clone();
                    }
                }
                let country = names(&v["production_countries"]);
                fields["country"] = json!(if country.is_empty() {
                    names(&v["origin_country"])
                } else {
                    country
                });
                fields["language"] = v["original_language"].clone();
                fields["backdrop"] = json!(tmdb_image(&v["backdrop_path"]));
                if string(&fields["backdrop"]).is_empty() {
                    fields["backdrop"] = json!(
                        art(&v, "backdrops", &self.lang, false, "w1280").or_else(|| string(
                            &fields["gallery"]
                        )
                        .lines()
                        .next()
                        .map(str::to_owned))
                    );
                }
                fields["logo"] = json!(super::harvest::providers::media::tmdb::artwork(
                    &v, "logos", &self.lang, false, "w500"
                ));
                fields["companies"] = json!(names(&v["production_companies"]));
                fields["_credits"] = people::credits(&v["credits"]);
                fields["actors"] = json!(names(&v["credits"]["cast"]));
                fields["characters"] = json!(
                    v["credits"]["cast"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|i| i["character"].as_str())
                        .take(32)
                        .collect::<Vec<_>>()
                        .join("、")
                );
                fields["directors"] = json!(
                    v["credits"]["crew"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|i| i["job"] == "Director")
                        .filter_map(|i| i["name"].as_str())
                        .collect::<Vec<_>>()
                        .join("、")
                );
                fields["imdb"] = v["external_ids"]["imdb_id"].clone();
                fields["wikidata"] = v["external_ids"]["wikidata_id"].clone();
            }
            "bangumi" => {
                fields["rating"] = v["rating"]["score"].clone();
                fields["votes"] = v["rating"]["total"].clone();
                fields["bangumiScore"] = fields["rating"].clone();
                fields["bangumiVotes"] = fields["votes"].clone();
                fields["tags"] = json!(names(&v["tags"]));
                if let Ok(characters) = self.cast(id).await {
                    fields["characters"] = json!(names(&characters));
                    let voices = characters
                        .as_array()
                        .into_iter()
                        .flatten()
                        .flat_map(|c| c["actors"].as_array().into_iter().flatten())
                        .map(|a| string(&a["name"]))
                        .take(48)
                        .collect::<Vec<_>>();
                    fields["voices"] = json!(voices.join("、"));
                    fields["_credits"] = characters;
                }
            }
            _ => {
                fields["rating"] = v["rating"]["average"].clone();
                fields["country"] = v["network"]["country"]["name"].clone();
                fields["language"] = v["language"].clone();
                fields["imdb"] = v["externals"]["imdb"].clone();
                fields["actors"] = json!(
                    v["_embedded"]["cast"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|i| i["person"]["name"].as_str())
                        .take(32)
                        .collect::<Vec<_>>()
                        .join("、")
                );
            }
        }
        if string(&fields["title"]).is_empty() {
            return Err(fail());
        }
        if self.kind == "tv"
            && let (Ok(s), Ok(e)) = (season.parse::<u32>(), episode.parse::<u32>())
        {
            let ep = match self.name.as_str() {
                "tmdb" if !group.is_empty() => {
                    let groups = self
                        .shared(self.get(&format!("/tv/episode_group/{group}")))
                        .await?;
                    fields["_groups"] = groups["groups"].clone();
                    let season = groups["groups"]
                        .as_array()
                        .and_then(|a| a.iter().find(|g| g["order"] == s))
                        .ok_or_else(fail)?;
                    fields["seasonTitle"] = season["name"].clone();
                    season["episodes"]
                        .as_array()
                        .and_then(|a| {
                            a.iter()
                                .find(|v| v["order"].as_u64() == e.checked_sub(1).map(u64::from))
                        })
                        .cloned()
                        .ok_or_else(fail)?
                }
                "bangumi" => self.bangumi_episode(id, s, e).await?,
                _ => match self.batch_episode(id, s, e).await {
                    Some(row) => row,
                    None => {
                        let path = if self.name == "tmdb" {
                            format!(
                                "/tv/{id}/season/{s}/episode/{e}?append_to_response=translations"
                            )
                        } else {
                            format!("/shows/{id}/episodebynumber?season={s}&number={e}")
                        };
                        self.shared(self.get(&path))
                            .await
                            .map(|ep| (*ep).clone())
                            .map_err(|error| {
                                if error.code == connectrpc::ErrorCode::NotFound {
                                    ConnectError::not_found(format!(
                                        "未找到 S{s:02}E{e:02}（HTTP 404），请核对分季和集号"
                                    ))
                                } else {
                                    error
                                }
                            })?
                    }
                },
            };
            if self.name == "tmdb"
                && group.is_empty()
                && (ep.get("season_number").is_some_and(|n| n != s)
                    || ep.get("episode_number").is_some_and(|n| n != e))
            {
                return Err(fail());
            }
            fields["episodeAirDate"] = json!(first(&ep, &["air_date", "airdate"]));
            fields["episodeTitle"] = json!(if self.lang.starts_with("zh") {
                first(&ep, &["name_cn", "name"])
            } else {
                first(&ep, &["name", "name_cn"])
            });
            fields["episodeSummary"] = json!(first(&ep, &["overview", "desc", "summary"]));
            if self.name == "tmdb" {
                collector::tmdb_episode(&ep, &mut fields, &self.lang);
            }
            fields["still"] = json!(tmdb_image(&ep["still_path"]));
        }
        Ok(fields)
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
