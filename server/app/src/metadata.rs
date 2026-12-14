use crate::{
    db::{Result, invalid},
    *,
};
pub fn provider(s: &str) -> Result<()> {
    if matches!(s, "local" | "tmdb" | "bangumi" | "tvmaze" | "wikidata") {
        Ok(())
    } else {
        Err(invalid("来源无效"))
    }
}
pub fn valid_id(name: &str, id: &str) -> bool {
    let Some(digits) = (if name == "wikidata" {
        id.strip_prefix('Q')
    } else {
        Some(id)
    }) else {
        return false;
    };
    digits.bytes().all(|b| b.is_ascii_digit()) && digits.parse::<u64>().is_ok_and(|n| n > 0)
}
use chrono::{NaiveDate, Utc};
use db::offline;
use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Integer, Text},
};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::sync::LazyLock;
static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent("MyMedia/0.1 (home media library)")
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
});
static NETWORK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
#[derive(QueryableByName)]
struct Data {
    #[diesel(sql_type=Text)]
    data: String,
}
struct Source {
    name: String,
    base: String,
    key: String,
    lang: String,
    kind: String,
}
fn fail() -> ConnectError {
    invalid("来源不可用，请检查服务凭据或稍后再试")
}
fn string(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().into(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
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
async fn fetch(request: RequestBuilder) -> Result<Value> {
    let _permit = NETWORK.acquire().await.map_err(offline)?;
    let mut res = request
        .send()
        .await
        .map_err(|_| fail())?
        .error_for_status()
        .map_err(|_| fail())?;
    let mut buf = vec![];
    while let Some(part) = res.chunk().await.map_err(|_| fail())? {
        if buf.len() + part.len() > 8 * 1024 * 1024 {
            return Err(fail());
        }
        buf.extend_from_slice(&part);
    }
    serde_json::from_slice(&buf).map_err(|_| fail())
}
fn kind(category: &str, season: &str, requested: &str) -> String {
    if matches!(requested, "movie" | "tv") {
        return requested.into();
    }
    if category == "movie" || category == "documentary" && season.is_empty() {
        "movie".into()
    } else {
        "tv".into()
    }
}
impl Source {
    async fn load(pool: &db::Db, name: &str, lang: &str, kind: String) -> Result<Self> {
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
        if name == "tmdb" && key.is_empty() {
            return Err(invalid("请先保存 TMDB 读取令牌"));
        }
        // Only debug builds accept a loopback fixture, without production credentials.
        #[cfg(debug_assertions)]
        if let Ok(port) = env::var("MYMEDIA_FIXTURE_PORT")
            && let Ok(p) = port.parse::<u16>()
        {
            return Ok(Self {
                name: name.into(),
                base: format!("http://127.0.0.1:{p}/{name}"),
                key: String::new(),
                lang: lang.into(),
                kind,
            });
        }
        Ok(Self {
            name: name.into(),
            base: base.into(),
            key,
            lang: lang.into(),
            kind,
        })
    }
    fn get(&self, path: &str) -> RequestBuilder {
        let mut req = HTTP.get(format!("{}{path}", self.base));
        if self.name == "tmdb" {
            req = req.query(&[("language", &self.lang)]);
        }
        if !self.key.is_empty() && matches!(self.name.as_str(), "tmdb" | "bangumi") {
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
    async fn candidates(&self, title: &str, year: &str) -> Result<Vec<Candidate>> {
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
                let mut q = HTTP
                    .post(format!("{}/search/subjects?limit=12", self.base))
                    .json(&json!({"keyword":title,"filter":{"type":[2,6]}}));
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
        let v = fetch(req).await?;
        let list = if key.is_empty() { &v } else { &v[key] };
        Ok(list
            .as_array()
            .ok_or_else(fail)?
            .iter()
            .take(20)
            .map(|i| self.candidate(if self.name == "tvmaze" { &i["show"] } else { i }))
            .filter(|c| {
                valid_id(&self.name, &c.external_id)
                    && (year.is_empty() || c.year.is_empty() || c.year == year)
            })
            .collect())
    }
    async fn detail(&self, id: &str, season: &str, episode: &str, group: &str) -> Result<Value> {
        if !valid_id(&self.name, id) {
            return Err(fail());
        }
        let path = match self.name.as_str() {
            "tmdb" => format!(
                "/{}/{id}?append_to_response=credits,external_ids,images",
                self.kind
            ),
            "bangumi" => format!("/subjects/{id}"),
            "tvmaze" => format!("/shows/{id}?embed=cast"),
            _ => format!("/wiki/Special:EntityData/{id}.json"),
        };
        let v = fetch(self.get(&path)).await?;
        if self.name == "wikidata" {
            let entity = &v["entities"][id];
            let lang = self.lang.split('-').next().unwrap_or("zh");
            return Ok(
                json!({"title":entity["labels"][lang]["value"],"summary":entity["descriptions"][lang]["value"],"wikidata":id,"imdb":entity["claims"]["P345"][0]["mainsnak"]["datavalue"]["value"]}),
            );
        }
        let c = self.candidate(&v);
        if c.title.is_empty() {
            return Err(fail());
        }
        let mut fields = json!({"title":c.title,"original":c.original,"date":first(&v,&["release_date","first_air_date","date","premiered"]),"summary":c.summary,"poster":c.poster,"genres":names(&v["genres"]),"status":v["status"],"ended":first(&v,&["last_air_date","ended"]),"mediaType":self.kind});
        match self.name.as_str() {
            "tmdb" => {
                fields["rating"] = v["vote_average"].clone();
                fields["backdrop"] = json!(tmdb_image(&v["backdrop_path"]));
                fields["logo"] = json!(tmdb_image(&v["images"]["logos"][0]["file_path"]));
                fields["companies"] = json!(names(&v["production_companies"]));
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
                fields["tags"] = json!(names(&v["tags"]));
            }
            _ => {
                fields["rating"] = v["rating"]["average"].clone();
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
        if self.kind == "tv"
            && let (Ok(s), Ok(e)) = (season.parse::<u32>(), episode.parse::<u32>())
        {
            let ep = match self.name.as_str() {
                "tmdb" if !group.is_empty() => {
                    let groups = fetch(self.get(&format!("/tv/episode_group/{group}"))).await?;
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
                "tmdb" => fetch(self.get(&format!("/tv/{id}/season/{s}/episode/{e}"))).await?,
                "bangumi" => {
                    let page = fetch(self.get(&format!(
                        "/episodes?subject_id={id}&type={}&limit=100&offset={}",
                        u8::from(s == 0),
                        e.saturating_sub(1) / 100 * 100
                    )))
                    .await?;
                    page["data"]
                        .as_array()
                        .and_then(|a| a.iter().find(|i| i["sort"].as_f64() == Some(f64::from(e))))
                        .cloned()
                        .ok_or_else(fail)?
                }
                _ => {
                    fetch(self.get(&format!(
                        "/shows/{id}/episodebynumber?season={s}&number={e}"
                    )))
                    .await?
                }
            };
            fields["episodeTitle"] = json!(if self.lang.starts_with("zh") {
                first(&ep, &["name_cn", "name"])
            } else {
                first(&ep, &["name", "name_cn"])
            });
            fields["episodeSummary"] = json!(first(&ep, &["overview", "desc", "summary"]));
            fields["still"] = json!(tmdb_image(&ep["still_path"]));
        }
        Ok(fields)
    }
}
pub async fn search(pool: &db::Db, r: CandidatesRequest) -> Result<CandidatesResponse> {
    if r.title.trim().is_empty()
        || r.title.len() > 256
        || (!r.year.is_empty() && (r.year.len() != 4 || r.year.parse::<u16>().is_err()))
    {
        return Err(invalid("请输入名称及可选的四位年份"));
    }
    let row=sql_query("SELECT json_build_array(language,kind)::text AS data FROM mymedia.library WHERE id=$1::uuid").bind::<Text,_>(r.library_id).get_result::<Data>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let [lang, category]: [String; 2] = serde_json::from_str(&row.data).map_err(offline)?;
    let src = Source::load(pool, &r.provider, &lang, kind(&category, "", &r.media_type)).await?;
    Ok(CandidatesResponse {
        matches: src.candidates(r.title.trim(), &r.year).await?,
        ..Default::default()
    })
}
fn refresh_days(fields: &Value, custom: i32, today: NaiveDate) -> i32 {
    if custom > 0 {
        return custom;
    }
    if string(&fields["title"]).is_empty() || string(&fields["summary"]).is_empty() {
        return 1;
    }
    let date = match string(&fields["status"]).to_lowercase().as_str() {
        "ended" | "canceled" | "完结" => string(&fields["ended"]),
        "released" => string(&fields["date"]),
        _ => return 1,
    };
    match NaiveDate::parse_from_str(&date, "%Y-%m-%d") {
        Ok(d) if (today - d).num_days() >= 30 => 30,
        Ok(d) if d <= today => 7,
        _ => 1,
    }
}
fn merge(old: &mut Value, new: &Value, locks: &[String], force: bool) {
    for key in catalog::FIELDS {
        let v = string(&new[key]);
        if v.is_empty() || locks.iter().any(|s| s == key) {
            continue;
        }
        if force || string(&old[key]).is_empty() || matches!(*key, "rating" | "status" | "ended") {
            old[key] = json!(v)
        }
    }
}
#[derive(serde::Deserialize)]
struct Job {
    id: String,
    claim: String,
    revision: i64,
    path: String,
    root: String,
    fingerprint: String,
    kind: String,
    language: String,
    series: String,
    year: String,
    season: String,
    episode: String,
    fields: Value,
    locked: Vec<String>,
    provider: String,
    external_id: String,
    force_refresh: bool,
    days: i32,
    thumbnail: String,
}
async fn collect(pool: &db::Db, job: &Job) -> Result<Option<(String, Value)>> {
    let src = Source::load(
        pool,
        &job.provider,
        &job.language,
        kind(&job.kind, &job.season, &string(&job.fields["mediaType"])),
    )
    .await?;
    let mut id = job.external_id.clone();
    if id.is_empty() {
        let hits = src.candidates(&job.series, &job.year).await?;
        let title = job.series.to_lowercase();
        let mut matching = hits.iter().filter(|h| {
            (h.title.to_lowercase() == title || h.original.to_lowercase() == title)
                && (job.year.is_empty() || h.year == job.year)
        });
        let Some(hit) = matching.next() else {
            return Ok(None);
        };
        if matching.next().is_some() || src.name == "wikidata" {
            return Ok(None);
        }
        id = hit.external_id.clone();
    }
    let fields = src
        .detail(
            &id,
            &job.season,
            &job.episode,
            &string(&job.fields["groupId"]),
        )
        .await?;
    Ok(Some((id, fields)))
}
async fn frame(job: &Job) -> String {
    if !job.thumbnail.is_empty() {
        return job.thumbnail.clone();
    }
    let dir = db::data().join("images/catalog");
    let stem = format!("{}-{}", job.id, job.claim);
    let temp = dir.join(format!("{stem}.png")).display().to_string();
    let output = dir.join(format!("{stem}.webp")).display().to_string();
    let ok = metrics::tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-v",
            "error",
            "-threads",
            "1",
            "-protocol_whitelist",
            "file",
            "-i",
            &job.path,
            "-frames:v",
            "1",
            "-vf",
            "scale=640:-2",
            &temp,
        ],
    )
    .await
        && (metrics::tool(
            "vips",
            &["thumbnail", &temp, &format!("{output}[Q=82]"), "480"],
        )
        .await
            || metrics::tool(
                "cwebp",
                &[
                    "-quiet", "-q", "82", "-resize", "480", "0", &temp, "-o", &output,
                ],
            )
            .await
            || metrics::tool(
                "ffmpeg",
                &[
                    "-nostdin",
                    "-v",
                    "error",
                    "-i",
                    &temp,
                    "-vf",
                    "scale=480:-2",
                    "-quality",
                    "82",
                    "-threads",
                    "1",
                    &output,
                ],
            )
            .await);
    let _ = tokio::fs::remove_file(temp).await;
    if ok {
        format!("/images/catalog/{stem}.webp")
    } else {
        String::new()
    }
}
async fn stale(pool: &db::Db, job: &Job) -> Result<()> {
    sql_query("WITH stale AS (
        UPDATE mymedia.catalog SET claim=NULL,claimed_until=NULL,fingerprint='',problem='等待重新检查文件',refresh_at=NULL,revision=revision+1
        WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3 RETURNING library_id
    ) UPDATE mymedia.library SET dirty_at=now() WHERE id IN (SELECT library_id FROM stale)")
        .bind::<Text,_>(&job.id).bind::<Text,_>(&job.claim).bind::<BigInt,_>(job.revision)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}
async fn refresh(pool: &db::Db) -> Result<bool> {
    use diesel::OptionalExtension;
    let row=sql_query("WITH due AS (
      SELECT c.id FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
      WHERE NOT removed AND missing_since IS NULL AND problem='' AND NOT (root=ANY(l.unavailable))
      AND refresh_at<=now() AND (claim IS NULL OR claimed_until<now())
      ORDER BY refresh_at,c.id LIMIT 1 FOR UPDATE OF c SKIP LOCKED)
      UPDATE mymedia.catalog c SET claim=gen_random_uuid(),claimed_until=now()+interval '2 minutes'
      FROM due,mymedia.library l WHERE c.id=due.id AND l.id=c.library_id
      RETURNING (to_jsonb(c)||jsonb_build_object('kind',l.kind,'language',l.language,'days',COALESCE((l.rules->>'refreshDays')::int,0)))::text AS data")
      .get_result::<Data>(&mut db::connection(pool).await?).await.optional().map_err(offline)?;
    let Some(row) = row else { return Ok(false) };
    let mut j: Job = serde_json::from_str(&row.data).map_err(offline)?;
    let fresh = || scanner::same(&j.path, &j.fingerprint) && jobs::check_root(&j.root).is_some();
    if !fresh() {
        stale(pool, &j).await?;
        return Ok(true);
    }
    let thumbnail = frame(&j).await;
    let (id, note, days) = if j.provider == "local" {
        (String::new(), "等待指定来源", 0)
    } else {
        match collect(pool, &j).await {
            Ok(Some((id, new))) => {
                merge(&mut j.fields, &new, &j.locked, j.force_refresh);
                (
                    id,
                    "已采集",
                    refresh_days(&j.fields, j.days, Utc::now().date_naive()),
                )
            }
            Ok(None) => (String::new(), "无唯一匹配，请确认", 1),
            Err(_) => (j.external_id.clone(), "采集失败，稍后重试", -1),
        }
    };
    let n = if fresh() {
        sql_query("UPDATE mymedia.catalog SET external_id=$4,fields=$5::jsonb,note=$6,thumbnail=$7,
        claim=NULL,claimed_until=NULL,revision=revision+1,force_refresh=force_refresh AND $8<0,
        refresh_at=CASE WHEN $8=0 THEN NULL WHEN $8<0 THEN now()+interval '15 minutes' ELSE now()+make_interval(days=>$8) END
        WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3 AND claimed_until>now() AND NOT removed")
        .bind::<Text,_>(&j.id).bind::<Text,_>(&j.claim).bind::<BigInt,_>(j.revision).bind::<Text,_>(id)
        .bind::<Text,_>(j.fields.to_string()).bind::<Text,_>(note).bind::<Text,_>(&thumbnail).bind::<Integer,_>(days)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?
    } else {
        stale(pool, &j).await?;
        0
    };
    if n == 0 && j.thumbnail.is_empty() && !thumbnail.is_empty() {
        let _ = tokio::fs::remove_file(db::data().join(thumbnail.trim_start_matches('/'))).await;
    }
    Ok(true)
}
pub async fn worker(system: Arc<System>) {
    loop {
        let delay = if let Ok(pool) = system.ready().await
            && matches!(refresh(pool).await, Ok(true))
        {
            if playback::active() { 2000 } else { 100 }
        } else {
            1500
        };
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refresh_schedule_and_locks() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let mut f = json!({"title":"自定","summary":"简介","status":"Ended","ended":"2026-11-14"});
        assert_eq!(refresh_days(&f, 0, today), 30);
        f["ended"] = json!("2026-11-15");
        assert_eq!(refresh_days(&f, 0, today), 7);
        f["status"] = json!("Returning Series");
        assert_eq!(refresh_days(&f, 0, today), 1);
        assert_eq!(refresh_days(&json!({}), 0, today), 1);
        assert_eq!(refresh_days(&f, 11, today), 11);
        merge(
            &mut f,
            &json!({"summary":"","title":"新值","rating":8.9}),
            &["title".into()],
            true,
        );
        assert_eq!(f["title"], "自定");
        assert_eq!(f["summary"], "简介");
        assert_eq!(f["rating"], "8.9");
    }
}
