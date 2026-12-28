// Only use reviewed local episode links. A provider's season order alone
// cannot identify a local episode, particularly for split seasons and OVAs.
use super::Job;
use crate::{
    db::{self, TextRow},
    metadata::{Source, chinese_field, chinese_text, string},
};
use chrono::NaiveDate;
use connectrpc::ConnectError;
use diesel::{
    sql_query,
    sql_types::{Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::LazyLock;
use tokio::io::AsyncReadExt;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    library_id: String,
    season: u32,
    episode: u32,
    tmdb: u32,
    tmdb_season: u32,
    tmdb_episode: u32,
    bangumi: u32,
    bangumi_episode: u32,
    #[serde(deserialize_with = "date")]
    air: NaiveDate,
    #[serde(default, deserialize_with = "reviewed_date")]
    bangumi_air: Option<NaiveDate>,
}

fn reviewed_date<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<NaiveDate>, D::Error> {
    date(d).map(Some)
}

fn date<'de, D: serde::Deserializer<'de>>(d: D) -> Result<NaiveDate, D::Error> {
    String::deserialize(d)?
        .parse()
        .map_err(serde::de::Error::custom)
}

type Links = HashMap<(String, u32, u32, u32), Link>;

pub(super) fn parse(bytes: &[u8]) -> Option<Links> {
    let mut links = Links::new();
    for row in serde_json::from_slice::<Vec<Link>>(bytes).ok()? {
        let key = (row.library_id.clone(), row.tmdb, row.season, row.episode);
        if row.library_id.is_empty()
            || [
                row.tmdb,
                row.episode,
                row.tmdb_episode,
                row.bangumi,
                row.bangumi_episode,
            ]
            .contains(&0)
            || links.insert(key, row).is_some()
        {
            return None;
        }
    }
    Some(links)
}

static LINKS: LazyLock<Links> = LazyLock::new(|| {
    match std::fs::read(db::data().join("config/episode-map.json")) {
        Ok(bytes) => {
            if let Some(links) = parse(&bytes) {
                return links;
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Links::new(),
        Err(_) => (),
    }
    tracing::warn!("无法读取分集映射或存在重复项，忽略 episode-map.json");
    Links::new()
});

// A file identity takes precedence over a season-wide rule. Never silently
// fall through to a different episode if a reviewed upstream link disappears.
pub(super) fn lookup(job: &Job) -> db::Result<Option<Link>> {
    if job.kind != "anime"
        || job.fields["mediaType"] == "movie"
        || !string(&job.fields["groupId"]).is_empty()
    {
        return Ok(None);
    }
    let (Some(tmdb), Ok(season), Ok(episode)) = (
        job.tmdb_hint().and_then(|id| id.parse::<u32>().ok()),
        job.season.parse(),
        job.episode.parse(),
    ) else {
        return Ok(None);
    };
    if !job.automatic && !matches!(job.provider.as_str(), "tmdb" | "bangumi") {
        return Ok(None);
    }
    if job.provider == "tmdb" && job.external_id != tmdb.to_string() {
        return Ok(None);
    }
    let link = if let Some(data) = &job.identification {
        let target = &data["targets"][0];
        if data["targets"].as_array().is_none_or(|a| a.len() != 1)
            || target["type"] != "tv"
            || target["id"] != tmdb
            || (!data["verified"].is_null() && data["verified"] != *target)
        {
            return Err(ConnectError::failed_precondition(
                "已核对的 Bangumi 分集不再唯一对应当前 TMDB 作品，请复核映射",
            ));
        }
        serde_json::from_value(
            json!({"library_id":job.library_id,"tmdb":tmdb,"season":season,"episode":episode,
            "tmdb_season":target["season"],"tmdb_episode":target["episode"],"air":data["air"],
            "bangumi":data["bangumi"],"bangumi_episode":data["bangumi_episode"]}),
        )
        .map_err(|_| ConnectError::failed_precondition("分集映射缺少编号或日期"))?
    } else if let Some(local) = LINKS.get(&(job.library_id.clone(), tmdb, season, episode)) {
        local.clone()
    } else {
        return Ok(None);
    };
    let subject = string(&job.fields["bangumiId"]);
    let matches_provider = match job.provider.as_str() {
        "auto" => job.automatic,
        "tmdb" => job.external_id == tmdb.to_string(),
        "bangumi" => {
            job.external_id == link.bangumi.to_string()
                || (job.automatic && subject == job.external_id)
        }
        _ => false,
    };
    let matches_subject = subject.is_empty()
        || subject == link.bangumi.to_string()
        || (job.automatic && !job.locked.iter().any(|k| k == "bangumiId"));
    Ok((matches_provider && matches_subject).then_some(link))
}

// Only use the reverse index for already resolved TMDB coordinates. Multiple
// Bangumi hits, split episodes and unverifiable dates are not evidence.
pub(super) async fn supplement(pool: &db::Db, job: &Job, id: &str, fields: &mut Value) {
    let (Ok(show), Ok(season), Ok(episode), Ok(air)) = (
        id.parse::<i32>(),
        job.season.parse::<i32>(),
        job.episode.parse::<i32>(),
        string(&fields["episodeAirDate"]).parse::<NaiveDate>(),
    ) else {
        return;
    };
    let (subject, bid, inferred) = match reverse(pool, show, season, episode).await {
        Ok(Some([subject, bid])) => (subject, bid, false),
        Ok(None) if season > 0 && episode > 0 => {
            let Ok(mut c) = db::connection(pool).await else {
                return;
            };
            let rows = sql_query(include_str!("chapters.sql"))
                .bind::<Integer, _>(show)
                .bind::<Integer, _>(season)
                .bind::<Integer, _>(episode)
                .bind::<Text, _>(&job.language)
                .bind::<Text, _>(&job.library_id)
                .load::<TextRow>(&mut c)
                .await;
            let Ok(rows) = rows else {
                tracing::warn!("番剧篇章查询失败");
                return;
            };
            let [row] = rows.as_slice() else {
                if rows.len() > 1 {
                    fields["_mappingConflict"] = json!(true);
                }
                return;
            };
            let Ok([subject, bid]) = serde_json::from_str::<[u32; 2]>(&row.data) else {
                return;
            };
            (subject, bid, true)
        }
        Ok(None) => return,
        Err(e) => {
            fields[if e.code == connectrpc::ErrorCode::FailedPrecondition {
                "_mappingConflict"
            } else {
                "_pendingBangumi"
            }] = json!(true);
            return;
        }
    };
    if !string(&job.fields["bangumiId"]).is_empty()
        && string(&job.fields["bangumiId"]).parse::<u32>() != Ok(subject)
    {
        fields["_mappingConflict"] = json!(true);
        return;
    }
    if let Ok(mut src) = Source::load(pool, "bangumi", &job.language, "tv".into()).await {
        super::set_batch(&mut src, job);
        let ep = match src.linked_episode(subject, bid, air, None).await {
            Ok(ep) => ep,
            Err(e) => {
                if e.code != connectrpc::ErrorCode::FailedPrecondition {
                    fields["_pendingBangumi"] = json!(true);
                } else {
                    fields["_mappingConflict"] = json!(true);
                }
                return;
            }
        };
        enrich(fields, &ep, subject, &job.language);
        if inferred {
            fields["_inferredChapter"] = json!(true);
        } else if job.locked.is_empty() {
            fields["_identification"] = json!({"bid":bid,"air":air.to_string(),"target":{"type":"tv","id":show,"season":season,"episode":episode}});
        }
    }
}

pub(super) fn enrich(fields: &mut Value, ep: &Value, subject: u32, language: &str) {
    if language.starts_with("zh") {
        for (field, cn, original) in [
            ("episodeTitle", "name_cn", "name"),
            ("episodeSummary", "desc", "desc"),
        ] {
            if chinese_field(fields, field) {
                continue;
            }
            let chinese = string(&ep[cn]);
            let fallback = string(&ep[original]);
            let current = string(&fields[field]);
            if chinese_text(&chinese) {
                fields[field] = json!(chinese);
                fields["_zh"][field] = json!(true);
            } else if !fallback.is_empty()
                && (current.is_empty()
                    || (!crate::metadata::japanese(&current)
                        && crate::metadata::japanese(&fallback)))
            {
                // Preserve the source's original name, including an official
                // ordinal such as 第13話 when no descriptive title exists.
                fields[field] = json!(fallback);
                fields["_zh"][field] = json!(false);
            }
        }
    }
    fields["bangumiId"] = json!(subject.to_string());
}

// Text from a different episode must not win language fallback on rematch.
pub(super) fn clear_previous_episode(fields: &mut Value, locks: &[String]) {
    let Some(fields) = fields.as_object_mut() else {
        return;
    };
    if !locks.iter().any(|key| key == "episodeSummary") {
        fields.remove("_episodeSummarySource");
    }
    for key in [
        "_episodeFallback",
        "episodeTitle",
        "episodeSummary",
        "episodeAirDate",
        "still",
        "bangumiId",
        "bangumiScore",
        "bangumiVotes",
        "seasonTitle",
        "seasonPoster",
        "_inferredChapter",
    ] {
        if !locks.iter().any(|lock| lock == key) {
            fields.remove(key);
        }
    }
}

impl Link {
    pub(super) async fn collect(
        &self,
        pool: &db::Db,
        job: &Job,
        independently_verified: bool,
    ) -> db::Result<(String, String, Value)> {
        let id = self.tmdb.to_string();
        let subject = self.bangumi.to_string();
        let mut src = Source::load(pool, "tmdb", &job.language, "tv".into()).await?;
        super::set_batch(&mut src, job);
        let mut fields = src
            .detail(
                &id,
                &self.tmdb_season.to_string(),
                &self.tmdb_episode.to_string(),
                "",
            )
            .await
            .map_err(|e| {
                ConnectError::new(
                    e.code,
                    format!("TMDB 映射分集读取失败，{}", e.message.unwrap_or_default()),
                )
            })?;
        if string(&fields["episodeAirDate"]) != self.air.to_string() {
            return Err(ConnectError::failed_precondition(
                "TMDB 映射分集播出日期不符，请核对分集映射",
            ));
        }
        if src
            .guide(pool, &id, &self.tmdb_season.to_string(), "", &fields)
            .await
            .is_err()
        {
            tracing::warn!("无法更新映射分集表");
        }
        if self.bangumi_episode > 0 && (job.provider == "bangumi" || job.automatic) {
            let extra = async {
                let mut bgm = Source::load(pool, "bangumi", &job.language, "tv".into()).await?;
                super::set_batch(&mut bgm, job);
                let ep = bgm
                    .linked_episode(
                        self.bangumi,
                        self.bangumi_episode,
                        self.bangumi_air.unwrap_or(self.air),
                        (independently_verified && self.tmdb_season > 0)
                            .then_some(self.tmdb_episode),
                    )
                    .await?;
                if let Some(day) = self.bangumi_air
                    && string(&ep["airdate"]) != day.to_string()
                {
                    return Err(ConnectError::failed_precondition(
                        "Bangumi 播出日期与已核对的日期不符",
                    ));
                }
                Ok(ep)
            }
            .await;
            match extra {
                Ok(ep) => enrich(&mut fields, &ep, self.bangumi, &job.language),
                Err(e)
                    if job.automatic
                        && e.code == connectrpc::ErrorCode::FailedPrecondition
                        && independently_verified =>
                {
                    fields["_mappingConflict"] = json!(true);
                }
                Err(e)
                    if (job.provider == "bangumi" && !job.automatic)
                        || e.code == connectrpc::ErrorCode::FailedPrecondition =>
                {
                    return Err(ConnectError::new(
                        e.code,
                        format!(
                            "Bangumi 映射分集读取失败，{}",
                            e.message.unwrap_or_default()
                        ),
                    ));
                }
                Err(e) => {
                    fields["_pendingBangumi"] = json!(true);
                    tracing::warn!(code=?e.code, "Bangumi 分集暂不可用，保留 TMDB 资料并安排补查");
                }
            }
        }
        if job.provider == "bangumi" && !job.automatic {
            let mut src = Source::load(pool, "bangumi", &job.language, "tv".into()).await?;
            super::set_batch(&mut src, job);
            let mut primary = src.detail(&subject, "", "", "").await?;
            for key in [
                "episodeTitle",
                "episodeSummary",
                "episodeAirDate",
                "still",
                "bangumiId",
            ] {
                primary[key] = fields[key].take();
            }
            return Ok(("bangumi".into(), subject, primary));
        }
        fields["_mappedEpisode"] = json!(true);
        Ok(("tmdb".into(), id, fields))
    }
}

pub(super) fn sidecar(xml: &str) -> Option<u32> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("episodedetails") {
        return None;
    }
    let mut ids = root
        .children()
        .filter(|n| n.has_tag_name("uniqueid") && n.attribute("type") == Some("tvdb"));
    let id = ids.next()?.text()?.trim().parse().ok()?;
    (id > 0 && ids.next().is_none()).then_some(id)
}

async fn reverse(
    pool: &db::Db,
    show: i32,
    season: i32,
    episode: i32,
) -> db::Result<Option<[u32; 2]>> {
    let hits=sql_query("SELECT json_build_array(bangumi,bangumi_episode)::text AS data FROM mymedia.anime_episode
        WHERE targets->0->>'type'='tv' AND jsonb_array_length(targets)=1
        AND (targets->0->>'id')::integer=$1 AND (targets->0->>'season')::integer=$2 AND (targets->0->>'episode')::integer=$3 LIMIT 2")
        .bind::<Integer,_>(show).bind::<Integer,_>(season).bind::<Integer,_>(episode)
        .load::<TextRow>(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    match hits.as_slice() {
        [] => Ok(None),
        [hit] => serde_json::from_str(&hit.data)
            .map(Some)
            .map_err(db::offline),
        _ => Err(ConnectError::failed_precondition(
            "分集映射冲突，TMDB 分集对应多个 Bangumi 条目",
        )),
    }
}

// Older libraries may lack a sidecar. Require agreement between the existing
// subject, a single reverse match and the series guide before changing source.
async fn from_subject(
    pool: &db::Db,
    job: &Job,
    show: i32,
    season: u32,
    episode: u32,
) -> db::Result<Option<Link>> {
    if job.provider != "bangumi" || season != 1 || episode == 0 {
        return Ok(None);
    }
    let Ok(day) = NaiveDate::parse_from_str(&string(&job.fields["episodeAirDate"]), "%Y-%m-%d")
    else {
        return Ok(None);
    };
    let Some([bangumi, bangumi_episode]) = reverse(pool, show, 1, episode as i32).await? else {
        return Ok(None);
    };
    if job.external_id != bangumi.to_string() {
        return Ok(None);
    }
    let dates=sql_query("SELECT ep->>'air' data FROM mymedia.guide CROSS JOIN LATERAL jsonb_array_elements(entries) ep
        WHERE provider='tmdb' AND language=$1 AND external_id=$2 AND mapping='' AND ep->>'season'='1'
        AND ep->>'episode'=$3 AND ep->>'air' IS NOT NULL LIMIT 2")
        .bind::<Text,_>(&job.language).bind::<Text,_>(show.to_string()).bind::<Text,_>(episode.to_string())
        .load::<TextRow>(&mut db::connection(pool).await?).await.map_err(db::offline)?;
    let [row] = dates.as_slice() else {
        return Ok(None);
    };
    let Ok(air) = row.data.parse::<NaiveDate>() else {
        return Ok(None);
    };
    if (day - air).num_days().abs() > 1 {
        return Ok(None);
    }
    Ok(Some(Link {
        library_id: job.library_id.clone(),
        season,
        episode,
        tmdb: show as u32,
        tmdb_season: season,
        tmdb_episode: episode,
        bangumi,
        bangumi_episode,
        bangumi_air: None,
        air,
    }))
}

pub(super) async fn discover(pool: &db::Db, job: &Job) -> db::Result<Option<Link>> {
    if job.kind != "anime"
        || !job.automatic
        || !job.locked.is_empty()
        || job.identification.is_some()
        || job.fields["mediaType"] == "movie"
        || !string(&job.fields["groupId"]).is_empty()
    {
        return Ok(None);
    }
    let (Some(show), Ok(season), Ok(episode)) = (
        job.tmdb_hint().and_then(|id| id.parse::<i32>().ok()),
        job.season.parse(),
        job.episode.parse(),
    ) else {
        return Ok(None);
    };
    let path = Path::new(&job.path).with_extension("nfo");
    let Ok(file) = tokio::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await
    else {
        return from_subject(pool, job, show, season, episode).await;
    };
    if !file
        .metadata()
        .await
        .is_ok_and(|m| m.is_file() && m.len() <= 524288)
    {
        return Ok(None);
    }
    let mut xml = String::new();
    if file.take(524289).read_to_string(&mut xml).await.is_err() {
        return Ok(None);
    }
    let Some(tvdb) = sidecar(&xml) else {
        return from_subject(pool, job, show, season, episode).await;
    };
    let Ok(mut src) = Source::load(pool, "tmdb", &job.language, "tv".into()).await else {
        return Ok(None);
    };
    super::set_batch(&mut src, job);
    let found = src.find_episode(tvdb).await?;
    let conflict = || ConnectError::failed_precondition("分集映射冲突，请核对 TVDB 与 TMDB 编号");
    let ep = match found["tv_episode_results"].as_array().map(Vec::as_slice) {
        Some([ep]) => ep,
        Some([]) => return Ok(None),
        _ => return Err(conflict()),
    };
    if ep["show_id"] != show {
        return Err(conflict());
    }
    let s = string(&ep["season_number"])
        .parse::<i32>()
        .map_err(|_| conflict())?;
    let e = string(&ep["episode_number"])
        .parse::<i32>()
        .map_err(|_| conflict())?;
    if s < 0 || e <= 0 {
        return Err(conflict());
    }
    let [bangumi, bangumi_episode] = reverse(pool, show, s, e).await?.unwrap_or([0, 0]);
    Ok(Some(Link {
        library_id: job.library_id.clone(),
        season,
        episode,
        tmdb: show as u32,
        tmdb_season: s as u32,
        tmdb_episode: e as u32,
        bangumi,
        bangumi_episode,
        bangumi_air: None,
        air: string(&ep["air_date"]).parse().map_err(|_| conflict())?,
    }))
}
impl Link {
    pub(super) fn identity(&self) -> Value {
        json!({"bid":self.bangumi_episode,"air":self.air.to_string(),"target":{"id":self.tmdb,"season":self.tmdb_season,"episode":self.tmdb_episode,"type":"tv"}})
    }
}
