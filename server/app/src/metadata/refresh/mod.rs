use super::{Source, localized_field, string};
use crate::db::TextRow;
use crate::db::{Result, offline};
use crate::providers::valid_id;
use crate::{db, db::Database, library, media, resources};
use crate::{
    poster,
    prefetch::{Work, cache},
};
use chrono::Utc;
use collection::collect;
use diesel::OptionalExtension;
use diesel::sql_query;
use diesel::sql_types::{BigInt, Bool, Integer, Nullable, Text};
use diesel_async::RunQueryDsl;
pub(crate) use policy::plausible_translation;
use policy::{episode_interval, merge, ordinal, refresh_days};
use regex::Regex;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use thumbnail::frame;
use tokio::sync::{Mutex, watch};
use translation::{complete, translate};

mod collection;
mod mapping;
mod movie;
mod policy;
mod thumbnail;
mod translation;

#[derive(serde::Deserialize)]
struct Job {
    id: String,
    claim: String,
    library_id: String,
    queued_ms: u64,
    #[serde(skip, default = "Instant::now")]
    claimed: Instant,
    revision: i64,
    path: String,
    root: String,
    fingerprint: String,
    #[serde(default)]
    needs_video_details: bool,
    identification: Option<Value>,
    kind: String,
    language: String,
    series: String,
    year: String,
    season: String,
    episode: String,
    fields: Value,
    locked: Vec<String>,
    provider: String,
    #[serde(default)]
    public_translation: bool,
    automatic: bool,
    external_id: String,
    force_refresh: bool,
    days: i32,
    thumbnail: String,
}

pub(crate) fn tmdb_hint<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[tmdbid=([0-9]+)\]").unwrap());
    path_id(path, root, &TAG, "tmdb")
}

pub(crate) fn bangumi_hint<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\[bangumiid=([0-9]+)\]").unwrap());
    path_id(path, root, &TAG, "bangumi")
}

fn path_id<'a>(path: &'a str, root: &str, tag: &Regex, provider: &str) -> Option<&'a str> {
    let relative = Path::new(path).strip_prefix(root).ok()?.to_str()?;
    let mut ids = tag
        .captures_iter(relative)
        .map(|m| m.get(1).unwrap().as_str());
    let first = ids.next()?;
    (valid_id(provider, first) && ids.all(|id| id == first)).then_some(first)
}

impl Job {
    fn tmdb_hint(&self) -> Option<&str> {
        tmdb_hint(&self.path, &self.root).or_else(|| {
            if self.provider == "tmdb" && !self.external_id.is_empty() {
                return Some(&self.external_id);
            }
            self.fields["_tmdbHint"]
                .as_str()
                .filter(|id| valid_id("tmdb", id))
        })
    }
}

fn set_batch(src: &mut Source, job: &Job) {
    if !job.season.is_empty() || job.kind == "movie" {
        if let Some((_, force)) = &mut src.cache {
            *force = job.force_refresh;
        }
        src.batch = Some((
            job.library_id.clone(),
            job.claimed
                .checked_sub(Duration::from_millis(job.queued_ms))
                .unwrap_or(job.claimed),
        ));
    }
}

async fn stale(pool: &db::Db, job: &Job) -> Result<()> {
    // Losing the mount during collection does not imply a changed file.
    // Keep the original due time and retry budget until the root returns.
    if library::check_root(&job.root).is_none() {
        sql_query(
            "WITH released AS (
            UPDATE mymedia.catalog SET claim=NULL,claimed_until=NULL
            WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3
            RETURNING library_id,root
        ) UPDATE mymedia.library l SET unavailable=array_append(l.unavailable,r.root)
          FROM released r WHERE l.id=r.library_id AND NOT l.retired
          AND r.root=ANY(l.roots) AND NOT r.root=ANY(l.unavailable)",
        )
        .bind::<Text, _>(&job.id)
        .bind::<Text, _>(&job.claim)
        .bind::<BigInt, _>(job.revision)
        .execute(&mut db::connection(pool).await?)
        .await
        .map_err(offline)?;
        return Ok(());
    }
    sql_query("WITH stale AS (
        UPDATE mymedia.catalog SET claim=NULL,claimed_until=NULL,fingerprint=fingerprint||':stale',problem='等待重新检查文件',refresh_at=NULL,revision=revision+1
        WHERE id=$1::uuid AND claim=$2::uuid AND revision=$3 RETURNING library_id
    ) UPDATE mymedia.library SET dirty_at=now() WHERE id IN (SELECT library_id FROM stale)")
        .bind::<Text,_>(&job.id).bind::<Text,_>(&job.claim).bind::<BigInt,_>(job.revision)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

const TITLES: [(&str, &str); 2] = [
    ("title", "_verifiedTitle"),
    ("original", "_verifiedOriginal"),
];

// A merge can retain an unlocked edit. Only the current provider response can
// establish a public name. Original titles never enter the translation pipeline.
fn verified_titles(job: &Job, source: &Value) -> [bool; 2] {
    if !job.public_translation
        || !matches!(
            job.provider.as_str(),
            "tmdb" | "tvmaze" | "wikidata" | "bangumi" | "imdb"
        )
        || source["_mappingConflict"] == true
    {
        return [false; 2];
    }
    let fields = &job.fields;
    TITLES.map(|(key, _)| {
        let (Some(raw), Some(current)) = (source[key].as_str(), fields[key].as_str()) else {
            return false;
        };
        !job.locked.iter().any(|lock| lock == key)
            && !raw.trim().is_empty()
            && (current == raw
                || (key == "title"
                    && fields["_machine"][key] == current
                    && fields["_machineSource"][key] == raw
                    && fields["_machineTarget"][key] == job.language
                    && plausible_translation(&job.language, current)
                    && !ordinal(current)))
    })
}

fn save_title_evidence(fields: &mut Value, evidence: [bool; 2]) {
    for ((_, marker), verified) in TITLES.into_iter().zip(evidence) {
        if verified {
            fields[marker] = Value::Bool(true);
        } else if let Some(map) = fields.as_object_mut() {
            map.remove(marker);
        }
    }
}

async fn refresh(pool: &db::Db, gate: &Mutex<()>) -> Result<bool> {
    let guard = gate.lock().await;
    let row=sql_query("WITH gate AS MATERIALIZED (SELECT mymedia.in_window('metadata') AND mymedia.work_claim('metadata',$1) locked), due AS (
      SELECT c.id FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id,gate
      WHERE gate.locked AND NOT removed AND missing_since IS NULL AND problem='' AND NOT (root=ANY(l.unavailable))
      AND c.note<>'等待入库整理' AND refresh_at<=now() AND (claim IS NULL OR claimed_until<now())
      ORDER BY refresh_priority DESC,refresh_at,c.id LIMIT 1 FOR UPDATE OF c SKIP LOCKED)
      UPDATE mymedia.catalog c SET claim=gen_random_uuid(),claimed_until=now()+interval '2 minutes'
      FROM due,mymedia.library l WHERE c.id=due.id AND l.id=c.library_id
      RETURNING ((to_jsonb(c)-'media_info')||jsonb_build_object(
      'needs_video_details',coalesce(NOT (c.media_info ? 'fileBytes'),true),
      'public_translation',l.provider<>'av' AND c.provider<>'av',
      'identification',(SELECT jsonb_build_object('bangumi',coalesce(e.bangumi,0),'bangumi_episode',coalesce(a.bangumi_episode,0),'targets',CASE WHEN a.bangumi_episode IS NULL THEN jsonb_build_array(a.verified_target) ELSE e.targets END,'air',a.air,'verified',a.verified_target)
        FROM mymedia.anime_identification a LEFT JOIN mymedia.anime_episode e USING(bangumi_episode)
        WHERE a.item_id=c.id AND a.fingerprint=c.fingerprint),'queued_ms',floor(greatest(0,extract(epoch from (now()-c.refresh_at))*1000))::bigint,'kind',l.kind,'automatic',l.provider='auto' AND (c.provider='auto' OR coalesce(c.fields->>'_automatic','')='true'),'language',l.language,'days',COALESCE((l.rules->>'refreshDays')::int,0)))::text AS data")
      .bind::<Bool,_>(resources::playback_active()).get_result::<TextRow>(&mut db::connection(pool).await?).await.optional().map_err(offline)?;
    drop(guard);
    let Some(row) = row else { return Ok(false) };
    let mut j: Job = serde_json::from_str(&row.data).map_err(offline)?;
    let fresh =
        |j: &Job| media::same(&j.path, &j.fingerprint) && library::check_root(&j.root).is_some();
    if !fresh(&j) {
        stale(pool, &j).await?;
        return Ok(true);
    }
    let details = if j.needs_video_details
        && matches!(
            j.kind.as_str(),
            "movie" | "series" | "anime" | "documentary"
        ) {
        media::probe::missing_video_details(&j.path, &j.fingerprint).await
    } else {
        None
    };
    let numbered = j.provider == "av";
    let thumbnail = if numbered || j.locked.iter().any(|k| k == "poster") {
        j.thumbnail.clone()
    } else {
        frame(&j).await
    };
    let mut covers = Vec::new();
    let mut identification = Value::Null;
    let failure_note;
    let mut translation_permit = None;
    let mut translation_pending = false;
    let mut collected = false;
    let mut title_evidence = [false; 2];
    let (id, note, days) = if j.provider == "local" {
        (String::new(), "等待指定来源", 0)
    } else {
        match collect(pool, &j, &mut covers).await {
            Ok(Some((_, id, _))) if id.is_empty() => (id, "已本地识别，未配置 TMDB", 1),
            Ok(Some((provider, id, new))) => {
                if j.automatic
                    && new["_mappedEpisode"] == true
                    && (j.provider == "bangumi"
                        || j.fields["episodeAirDate"] != new["episodeAirDate"])
                {
                    mapping::clear_previous_episode(&mut j.fields, &j.locked);
                }
                identification = new["_identification"].clone();
                if new["_inferredChapter"] == true {
                    j.fields["_inferredChapter"] = json!(true);
                } else if new.get("_identification").is_some() {
                    j.fields.as_object_mut().unwrap().remove("_inferredChapter");
                }
                if new["_aiMatch"] == true {
                    j.fields["_aiMatch"] = json!({"provider":provider,"id":id});
                }
                collected = new["_mappingConflict"] != true && new["_pendingBangumi"] != true;
                j.provider = provider;
                if j.automatic {
                    j.fields["_automatic"] = json!(true);
                }
                covers.push(string(&new["poster"]));
                if numbered
                    && (j.language.starts_with("zh") || j.language.starts_with("ja"))
                    && !j.locked.iter().any(|key| key == "summary")
                    && string(&j.fields["summary"]).contains("JAV Database")
                {
                    j.fields["summary"] = Value::Null;
                }
                if let Some(aliases) = new["aliases"].as_str().filter(|a| !a.is_empty()) {
                    j.fields["_sourceAliases"] = json!(aliases);
                }
                merge(&mut j.fields, &new, &j.locked, j.force_refresh, &j.language);
                complete(pool, &mut j, &new).await;
                (translation_permit, translation_pending) =
                    translate(pool, &mut j, &id, &new).await;
                // A missing episode plot or pending translation of other
                // fields does not invalidate a separately verified title.
                title_evidence = verified_titles(&j, &new);
                translation::summary_sources(&mut j.fields, &new, &j.locked);
                if j.kind == "anime"
                    && j.language.starts_with("zh")
                    && !j.episode.is_empty()
                    && !numbered
                {
                    let text = ["episodeTitle", "episodeSummary"].map(|k| string(&j.fields[k]));
                    let has_ja = text.iter().any(|v| super::japanese(v));
                    let original = text
                        .iter()
                        .any(|v| super::japanese(v) && super::foreign_script(v));
                    j.fields["_episodeFallback"] = if has_ja
                        && !text
                            .iter()
                            .any(|v| v.chars().any(|c| matches!(c, '가'..='힣')))
                    {
                        json!(if original { "ja" } else { "zh" })
                    } else {
                        Value::Null
                    };
                }
                if j.provider == "av"
                    && !j.locked.iter().any(|f| f == "poster")
                    && crate::poster::is_poster(&string(&new["poster"]))
                {
                    j.fields["poster"] = new["poster"].clone();
                }
                (
                    id,
                    if new["_mappingConflict"] == true {
                        "已采集，分集资料待自动复查"
                    } else if new["_pendingBangumi"] == true {
                        "已采集，分集资料待补全"
                    } else if translation_pending {
                        "已采集，部分资料待翻译"
                    } else {
                        "已采集"
                    },
                    if new["_pendingBangumi"] == true
                        || j.days == 0
                            && !j.episode.is_empty()
                            && ["episodeTitle", "episodeSummary", "still"].iter().any(|k| {
                                !j.locked.iter().any(|s| s == k)
                                    && (string(&j.fields[k]).is_empty()
                                        || (localized_field(&j.language, k)
                                            && j.fields["_episodeFallback"] != "ja"
                                            && super::foreign_script(&string(&j.fields[k]))))
                            })
                    {
                        1
                    } else {
                        let days = refresh_days(&j.fields, j.days, Utc::now().date_naive());
                        if j.days == 0
                            && (j.fields["_episodeFallback"] == "ja"
                                || ordinal(&string(&j.fields["episodeTitle"]))
                                || new["_mappingConflict"] == true)
                        {
                            days.min(7)
                        } else {
                            days
                        }
                    },
                )
            }
            Ok(None) if numbered => (String::new(), "未识别到番号", 0),
            Ok(None) => (String::new(), "未找到唯一匹配", 1),
            Err(_) if numbered => (j.external_id.clone(), "番号来源暂无有效资料", -1),
            Err(error) => {
                failure_note = error.message.unwrap_or_else(|| "元数据来源不可用".into());
                (j.external_id.clone(), failure_note.as_str(), -1)
            }
        }
    };
    // Never carry proof across a failed refresh or an inconclusive match.
    save_title_evidence(&mut j.fields, title_evidence);
    // Keep private artwork local and never take a shared root's poster.
    if numbered
        && string(&j.fields["poster"]).is_empty()
        && !j.locked.iter().any(|key| key == "poster")
        && let Some(url) = crate::poster::import(&j.path, &j.root, &j.claim).await
    {
        j.fields["poster"] = json!(url);
    }
    let thumbnail = thumbnail::best(&j, thumbnail, covers).await;
    for key in ["backdrop", "logo", "still"] {
        if numbered && key == "logo" {
            continue;
        }
        let current = string(&j.fields[key]);
        if j.locked.iter().any(|field| field == key)
            || (!current.is_empty() && !crate::poster::is_poster(&current))
        {
            continue;
        }
        let image = match key {
            "backdrop" => crate::poster::backdrop(&j.path, &j.root, &j.claim).await,
            "logo" => crate::poster::logo(&j.path, &j.root, &j.claim).await,
            _ => crate::poster::still(&j.path, &j.claim).await,
        };
        if let Some(url) = image {
            j.fields[key] = json!(url);
        } else if key == "still"
            && current.is_empty()
            && days >= 0
            && (!j.episode.is_empty()
                || j.kind == "movie"
                    && j.provider != "local"
                    && string(&j.fields["gallery"]).is_empty())
            && let Some(url) = thumbnail::episode_frame(&j).await
        {
            j.fields[key] = json!(url);
        }
    }
    // Only a full local jacket can double as the private backdrop.
    if numbered
        && string(&j.fields["backdrop"]).is_empty()
        && !j.locked.iter().any(|field| field == "backdrop")
    {
        let poster = string(&j.fields["poster"]);
        if crate::poster::is_poster(&poster) {
            let (width, height) = crate::poster::cover_size(&poster).await;
            if width > height && height > 0 {
                j.fields["backdrop"] = json!(poster);
            }
        }
    }
    // Local frame extraction can supply the last missing field.
    let days = if translation_pending && j.days == 0 {
        1
    } else if collected && !j.episode.is_empty() {
        episode_interval(&j.fields, j.days, days)
    } else {
        days
    };
    if !numbered {
        super::artwork::persist(&j.fields).await;
    }
    let n = if fresh(&j) {
        // A subtitle worker may publish new media_info while we fetch metadata.
        // On a revision change, compare every other catalogue column with the
        // claimed snapshot. jsonb_populate_record ignores the extra job fields.
        sql_query("WITH saved AS (UPDATE mymedia.catalog AS c SET provider=$9,external_id=$4,fields=$5::jsonb,thumbnail=$7,
        media_info=CASE WHEN $11::jsonb IS NULL OR media_info ? 'fileBytes' THEN media_info
            ELSE $11::jsonb||coalesce(media_info,'{}'::jsonb) END,
        series=CASE WHEN $9='av' AND $4<>''
            AND NOT ('series'=ANY(locked)) AND ltrim(series,'@')=$4 THEN $4 ELSE series END,
        note=CASE WHEN $8>=0 OR w.retries=0 THEN $6 WHEN refresh_failures>=w.retries THEN $6||'，次日自动重试'
                  ELSE $6||'，稍后重试' END,
        claim=NULL,claimed_until=NULL,revision=revision+1,force_refresh=force_refresh AND $8<0,
        refreshed_at=now(),refresh_failures=CASE WHEN $8<0 THEN refresh_failures+1 ELSE 0 END,
        refresh_at=CASE WHEN $8=0 OR ($8<0 AND w.retries=0) THEN NULL WHEN $8<0 AND refresh_failures>=w.retries THEN now()+interval '1 day'
         WHEN $8<0 THEN now()+make_interval(secs=>w.delay) ELSE now()+make_interval(days=>$8) END
        FROM (SELECT retries,delay FROM mymedia.work_limit WHERE kind='metadata') w
        WHERE id=$1::uuid AND claim=$2::uuid AND claimed_until>now() AND NOT removed
          AND (revision=$3 OR (revision>$3 AND c IS NOT DISTINCT FROM jsonb_populate_record(c,$12::jsonb-'revision')))
        RETURNING id,fingerprint),
        linked AS (INSERT INTO mymedia.anime_identification AS a(item_id,fingerprint,bangumi_episode,air,verified_target)
        SELECT id,fingerprint,nullif(($10::jsonb->>'bid')::int,0),($10::jsonb->>'air')::date,$10::jsonb->'target' FROM saved WHERE $10::jsonb->>'bid' IS NOT NULL
        ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,bangumi_episode=excluded.bangumi_episode,air=excluded.air,verified_target=excluded.verified_target WHERE a.fingerprint<>excluded.fingerprint)
        SELECT id FROM saved")
        .bind::<Text,_>(&j.id).bind::<Text,_>(&j.claim).bind::<BigInt,_>(j.revision).bind::<Text,_>(id)
        .bind::<Text,_>(j.fields.to_string()).bind::<Text,_>(note).bind::<Text,_>(&thumbnail).bind::<Integer,_>(days).bind::<Text,_>(&j.provider).bind::<Text,_>(identification.to_string())
        .bind::<Nullable<Text>,_>(details.map(|v|v.to_string()))
        .bind::<Text,_>(&row.data)
        .execute(&mut db::connection(pool).await?).await.map_err(offline)?
    } else {
        stale(pool, &j).await?;
        0
    };
    drop(translation_permit);
    if n > 0 {
        crate::storage::changed();
    }
    if n == 0
        && thumbnail != j.thumbnail
        && let Some(name) = thumbnail.strip_prefix("/images/catalog/")
        && name.ends_with(".webp")
        && !name.contains('/')
    {
        let _ = tokio::fs::remove_file(db::data().join("shared/images/catalog").join(name)).await;
    }
    Ok(true)
}

pub async fn worker(database: Arc<Database>, shutdown: watch::Receiver<()>) {
    let mut workers = tokio::task::JoinSet::new();
    // Both queues use the same nonblocking PostgreSQL advisory lock. Avoid
    // treating contention between our own workers as an empty queue.
    let claim_gate = Arc::new(Mutex::new(()));
    for lane in 0..4 {
        let gate = claim_gate.clone();
        let database = database.clone();
        let mut stop = shutdown.clone();
        workers.spawn(async move {
            let mut delay = lane * 300;
            let mut manual_first = lane % 2 == 0;
            loop {
                tokio::select! {
                    biased;
                    _ = stop.changed() => break,
                    _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                }
                delay = if let Ok(pool) = database.ready().await
                    && stop.has_changed().is_ok()
                    && {
                        manual_first = !manual_first;
                        let mut claimed = false;
                        for manual in [manual_first, !manual_first] {
                            let result = if manual {
                                super::harvest::step(pool, &gate).await
                            } else {
                                refresh(pool, &gate).await
                            };
                            if matches!(result, Ok(true)) {
                                claimed = true;
                                break;
                            }
                            if result.is_err() {
                                tracing::warn!(manual, "元数据任务领取或提交失败");
                            }
                        }
                        claimed
                    } {
                    if resources::playback_active() {
                        2000
                    } else {
                        10
                    }
                } else {
                    1500
                };
            }
        });
    }
    while workers.join_next().await.is_some() {}
}

#[cfg(test)]
mod tests;

fn preparation_key(lib: &str, lang: &str, provider: &str, id: &str) -> String {
    // Earlier private candidates had only a merged, localized cast string.
    let namespace = match provider {
        "av" => "work-av3",
        "series:tvmaze" => "work-series-v2",
        "wikidata" | "tmdb" => "work-linked-v1",
        _ => "work",
    };
    format!("{namespace}:{lib}:{lang}:{provider}:{id}")
}
async fn prepared(lib: &str, lang: &str, provider: &str, id: &str) -> Option<Value> {
    let raw = cache::read(&preparation_key(lib, lang, provider, id), 2 * 1024 * 1024).await?;
    let fields: Value = serde_json::from_slice(&raw).ok()?;
    fields.is_object().then_some(fields)
}
pub(crate) async fn prepare(pool: &db::Db, w: &Work, translate: bool) -> Option<Value> {
    // TMDB film and TV identifiers occupy different namespaces. A fixed source
    // must never read a candidate prepared under an automatic library policy.
    let provider = match (w.kind.as_str(), w.automatic) {
        ("movie", false) | ("series", _) => format!("{}:{}", w.kind, w.provider),
        _ => w.provider.clone(),
    };
    let key = preparation_key(&w.library, &w.language, &provider, &w.id);
    let localized = format!("localized:{key}");
    if let Some(bytes) = cache::read(&localized, 2 * 1024 * 1024).await
        && let Ok(data) = serde_json::from_slice(&bytes)
    {
        return Some(data);
    }
    let claim = format!("pre-{}", Utc::now().timestamp_micros());
    let data = if let Some(data) = prepared(&w.library, &w.language, &provider, &w.id).await {
        data
    } else {
        let mut data = if w.kind == "av" {
            let (_, id, fields) = super::harvest::private_movie(
                &format!("{}.mp4", w.id),
                &claim,
                &json!({}),
                &w.language,
            )
            .await
            .ok()??;
            if id != w.id {
                return None;
            }
            fields
        } else {
            let mut src =
                Source::load(pool, &w.provider, &w.language, super::kind(&w.kind, "", ""))
                    .await
                    .ok()?;
            src.batch = Some((w.library.clone(), Instant::now()));
            src.detail(&w.id, "", "", "").await.ok()?
        };
        if string(&data["title"]).is_empty() && string(&data["original"]).is_empty() {
            return None;
        }
        if w.provider == "tvmaze"
            && w.kind == "series"
            && media::language::chinese(&w.language)
            && let Ok(Some(title)) = tokio::time::timeout(
                Duration::from_secs(5),
                Source::series_wikidata(pool, &w.language).series_title(&w.id, &data),
            )
            .await
        {
            if string(&data["original"]).is_empty() {
                data["original"] = data["title"].clone();
            }
            data["title"] = json!(title);
            data["_titleLocale"] = json!(w.language);
        }
        if w.kind == "movie" && w.automatic {
            movie::enrich(
                pool,
                &w.library,
                &w.language,
                &w.provider,
                &w.id,
                &mut data,
                false,
            )
            .await;
        }
        if let Some(url) = data["poster"].as_str()
            && reqwest::Url::parse(url).is_ok_and(|u| {
                u.scheme() == "https"
                    && matches!(
                        u.host_str(),
                        Some("image.tmdb.org" | "lain.bgm.tv" | "static.tvmaze.com")
                    )
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.port().is_none()
            })
            && let Some(bytes) = super::source::cover_bytes(url).await
            && let Some(poster) = poster::import_cover(bytes, &claim).await
        {
            if w.kind == "movie"
                && let Some(name) = url.strip_prefix("https://image.tmdb.org/t/p/original/")
                && crate::providers::valid_artwork("w342", name)
            {
                data["_preview"] = json!(format!("https://image.tmdb.org/t/p/w342/{name}"));
            }
            data["poster"] = json!(poster);
        }
        // A temporary provider or artwork failure must not freeze a partial
        // search result in either 24-hour candidate cache.
        if w.kind == "movie"
            && w.automatic
            && (movie::missing(&data) || !poster::is_poster(&string(&data["poster"])))
        {
            return Some(if translate {
                translation::localize(w, data).await
            } else {
                data
            });
        }
        let _ = cache::store(&key, &serde_json::to_vec(&data).ok()?).await;
        data
    };
    if !translate {
        return Some(data);
    }
    let pending = translation::translation_inputs(&data, &data, &[], &w.language);
    let translated = translation::localize(w, data).await;
    if pending.iter().all(|(field, raw)| translated[field] != *raw) {
        let _ = cache::store(&localized, &serde_json::to_vec(&translated).ok()?).await;
    }
    Some(translated)
}
