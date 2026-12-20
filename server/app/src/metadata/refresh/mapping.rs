// Only use reviewed local episode links. A provider's season order alone
// cannot identify a local episode, particularly for split seasons and OVAs.
use super::{Data, Job, Source, db, string, tmdb_hint};
use chrono::NaiveDate;
use connectrpc::ConnectError;
use diesel::{sql_query, sql_types::Integer};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::LazyLock;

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
    match std::fs::read(db::data().join("episode-map.json")) {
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
        tmdb_hint(&job.path, &job.root).and_then(|id| id.parse::<u32>().ok()),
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
    let hits = {
        let Ok(mut conn) = db::connection(pool).await else {
            return;
        };
        sql_query("SELECT json_build_array(bangumi,bangumi_episode)::text AS data FROM mymedia.anime_episode
            WHERE targets->0->>'type'='tv' AND jsonb_array_length(targets)=1
            AND (targets->0->>'id')::integer=$1 AND (targets->0->>'season')::integer=$2 AND (targets->0->>'episode')::integer=$3 LIMIT 2")
            .bind::<Integer,_>(show).bind::<Integer,_>(season).bind::<Integer,_>(episode).load::<Data>(&mut conn).await
    };
    let Ok(rows) = hits else { return };
    let [hit] = rows.as_slice() else { return };
    let Ok([subject, bid]) = serde_json::from_str::<[u32; 2]>(&hit.data) else {
        return;
    };
    if let Ok(src) = Source::load(pool, "bangumi", &job.language, "tv".into()).await
        && let Ok(ep) = src.linked_episode(subject, bid, air).await
    {
        enrich(fields, &ep, subject, &job.language);
    }
}

fn enrich(fields: &mut Value, ep: &Value, subject: u32, language: &str) {
    if language.starts_with("zh") {
        for (field, key) in [("episodeTitle", "name_cn"), ("episodeSummary", "desc")] {
            if super::chinese_text(&string(&ep[key])) && !super::chinese_field(fields, field) {
                fields[field] = ep[key].clone();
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
    for key in [
        "episodeTitle",
        "episodeSummary",
        "episodeAirDate",
        "still",
        "bangumiId",
        "bangumiScore",
        "bangumiVotes",
        "seasonTitle",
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
        if job.provider == "bangumi" || job.automatic {
            let extra = async {
                let bgm = Source::load(pool, "bangumi", &job.language, "tv".into()).await?;
                bgm.linked_episode(self.bangumi, self.bangumi_episode, self.air)
                    .await
            }
            .await;
            match extra {
                Ok(ep) => enrich(&mut fields, &ep, self.bangumi, &job.language),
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
                Err(_) => tracing::warn!("Bangumi 分集未核实，仅使用 TMDB 资料"),
            }
        }
        if job.provider == "bangumi" && !job.automatic {
            let src = Source::load(pool, "bangumi", &job.language, "tv".into()).await?;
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
