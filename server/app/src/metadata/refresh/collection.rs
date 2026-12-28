use super::super::harvest::automatic::{self, Choice};
use super::super::{Source, chinese_text, kind, string};
use crate::db;
use crate::db::Result;
use crate::mymedia::v1::Candidate;
use crate::providers::valid_id;
use connectrpc::{ConnectError, ErrorCode};
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::time::Duration;

use super::{Job, bangumi_hint, mapping, policy::combine, set_batch, translation::enabled};

type Collected = (String, String, Value);

fn private_video(job: &Job) -> bool {
    [&job.root, &job.path].iter().any(|path| {
        path.split('/')
            .any(|part| part.eq_ignore_ascii_case(".private-video"))
    })
}

fn unbound_public(job: &Job) -> bool {
    // A malformed or conflicting explicit tag must not become a title lookup.
    let path = job
        .path
        .strip_prefix(&job.root)
        .unwrap_or(&job.path)
        .to_ascii_lowercase();
    job.external_id.is_empty()
        && job.locked.is_empty()
        && job.identification.is_none()
        && !private_video(job)
        && !path.contains("[tmdbid=")
        && !path.contains("[bangumiid=")
        && ["groupId", "bangumiId", "wikidata", "imdb", "_tmdbHint"]
            .iter()
            .all(|key| string(&job.fields[*key]).is_empty())
        && job.fields["_remember"].is_null()
}

pub(super) fn allow_wikidata_movie(job: &Job) -> bool {
    job.automatic
        && job.provider == "auto"
        && matches!(job.kind.as_str(), "movie" | "documentary")
        && job.fields["mediaType"] != "tv"
        && !job.year.is_empty()
        && job.episode.is_empty()
        && job.season.is_empty()
        && unbound_public(job)
}

pub(super) fn allow_wikidata_series(job: &Job) -> bool {
    job.kind == "series"
        && job.public_translation
        && matches!(job.provider.as_str(), "auto" | "tvmaze")
        && job.fields["mediaType"] != "movie"
        && job.season.parse::<u32>().is_ok_and(|n| n > 0)
        && job.episode.parse::<u32>().is_ok_and(|n| n > 0)
        && unbound_public(job)
}

async fn wikidata_movie(pool: &db::Db, job: &Job) -> Result<Option<Collected>> {
    let mut source = Source::load(pool, "wikidata", &job.language, "movie".into()).await?;
    set_batch(&mut source, job);
    Ok(source
        .wikidata_movie(&job.series, &job.year)
        .await?
        .map(|(id, fields)| ("wikidata".into(), id, fields)))
}

fn original_summary(fields: &Value) -> &Value {
    if fields["_machine"]["summary"] == fields["summary"]
        && fields["_machineSource"]["summary"].is_string()
    {
        &fields["_machineSource"]["summary"]
    } else {
        &fields["summary"]
    }
}

pub(super) fn allow_movie_plot(job: &Job, id: &str, fields: &Value) -> bool {
    let established = job.provider == "wikidata"
        && job.external_id == id
        && job.fields["wikidata"] == id
        && job.fields["_automatic"] == true;
    job.automatic
        && matches!(job.kind.as_str(), "movie" | "documentary")
        && job.season.is_empty()
        && job.episode.is_empty()
        && !job.root.ends_with("/.private-video")
        && !job.locked.iter().any(|key| key == "summary")
        && (established || allow_wikidata_movie(job))
        && fields["wikidata"] == id
        && fields["date"].as_str().and_then(|d| d.get(..4)) == Some(job.year.as_str())
        // A missing sitelink cannot justify reverting an existing verified plot.
        && (fields["_enwiki"].is_string() || established && job.fields["_summarySource"].is_object())
        && (string(&job.fields["summary"]).is_empty()
            || established
                && (job.fields["_summarySource"].is_object()
                    || original_summary(&job.fields) == &fields["summary"]))
}

fn chinese_series(fields: &Value) -> bool {
    matches!(
        fields["language"].as_str(),
        Some("Chinese" | "Mandarin" | "Cantonese")
    )
}

pub(super) fn allow_episode_plot(job: &Job, fields: &Value) -> bool {
    job.automatic
        && job.public_translation
        && job.kind == "series"
        && !private_video(job)
        && fields["_tvmazeEpisode"] == true
        && string(&fields["episodeSummary"]).is_empty()
        && string(&job.fields["groupId"]).is_empty()
        && (!chinese_series(fields) || job.locked.is_empty())
        && !job.locked.iter().any(|key| key == "episodeSummary")
        && (string(&job.fields["episodeSummary"]).is_empty()
            || job.fields["_episodeSummarySource"].is_object())
}

async fn episode_plot(pool: &db::Db, job: &Job, id: &str, fields: &mut Value) {
    if chinese_series(fields) && fields["episodeTitle"].as_str().is_some_and(chinese_text) {
        let mut wiki = Source::series_wikidata(pool, &job.language);
        let mut source = Source::chinese_wikipedia(pool);
        set_batch(&mut wiki, job);
        set_batch(&mut source, job);
        let _ = tokio::time::timeout(
            Duration::from_secs(8),
            source.supplement_chinese_episode(&wiki, id, fields, &job.season, &job.episode),
        )
        .await;
    } else {
        let mut source = Source::wikipedia(pool);
        set_batch(&mut source, job);
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            source.supplement_episode_summary(fields, &job.season, &job.episode),
        )
        .await;
    }
}

pub(super) async fn collect(
    pool: &db::Db,
    job: &Job,
    covers: &mut Vec<String>,
) -> Result<Option<Collected>> {
    let mut result = identify(pool, job, covers).await?;
    if job.automatic
        && matches!(job.kind.as_str(), "movie" | "documentary")
        && job.episode.is_empty()
        && job.season.is_empty()
        && let Some((provider, id, fields)) = &mut result
        && fields["mediaType"] != "tv"
    {
        super::movie::enrich(
            pool,
            &job.library_id,
            &job.language,
            provider,
            id,
            fields,
            job.force_refresh,
        )
        .await;
    }
    if let Some((provider, id, fields)) = &mut result
        && provider == "wikidata"
        && fields["_linkedPlot"] != true
        && allow_movie_plot(job, id, fields)
    {
        let mut source = Source::wikipedia(pool);
        set_batch(&mut source, job);
        if !matches!(
            tokio::time::timeout(
                Duration::from_secs(5),
                source.supplement_movie_summary(fields),
            )
            .await,
            Ok(Some(()))
        ) && job.fields["_summarySource"].is_object()
        {
            // Do not downgrade an earlier synopsis to a year/genre label on outage.
            fields["summary"] = original_summary(&job.fields).clone();
            fields["_summarySource"] = job.fields["_summarySource"].clone();
        }
    } else if let Some((provider, id, fields)) = &mut result
        && provider == "tvmaze"
        && allow_episode_plot(job, fields)
    {
        episode_plot(pool, job, id, fields).await;
    }
    Ok(result)
}

async fn identify(pool: &db::Db, job: &Job, covers: &mut Vec<String>) -> Result<Option<Collected>> {
    let mut unresolved = Vec::new();
    let result = collect_native(pool, job, covers, &mut unresolved).await?;
    if result.is_some()
        || unresolved.is_empty()
        || !job.external_id.is_empty()
        || job.root.ends_with("/.private-video")
        || job.series.trim().is_empty()
        || job.series.contains(['/', '\\'])
        || job.tmdb_hint().is_some()
        || !string(&job.fields["groupId"]).is_empty()
        || !string(&job.fields["bangumiId"]).is_empty()
        || !enabled("MYMEDIA_AUTO_AI_LIBRARIES", &job.library_id)
    {
        return Ok(result);
    }
    let movie = kind(&job.kind, &job.season, &string(&job.fields["mediaType"])) == "movie";
    let providers: Vec<_> = unresolved.iter().map(|(name, _)| *name).collect();
    let Some(choice) =
        automatic::suggest(&job.library_id, &job.series, &job.year, movie, unresolved).await
    else {
        return Ok(None);
    };
    let (names, title, id) = match choice {
        Choice::Match(name, id) => (vec![name], job.series.clone(), id),
        Choice::Search(title) => (providers, title, String::new()),
    };
    for name in names {
        if let Some((provider, id, mut fields)) =
            collect_one(pool, job, name, &id, &title, &mut Vec::new()).await?
        {
            if provider == "bangumi" {
                fields["bangumiId"] = json!(id);
            }
            fields["_aiMatch"] = json!(true);
            return Ok(Some((provider, id, fields)));
        }
    }
    Ok(None)
}

async fn collect_native<'a>(
    pool: &db::Db,
    job: &'a Job,
    covers: &mut Vec<String>,
    unresolved: &mut Vec<(&'a str, Vec<Candidate>)>,
) -> Result<Option<Collected>> {
    if job.kind == "movie"
        && (job.provider == "av"
            || (job.provider == "auto" && job.root.ends_with("/.private-video")))
    {
        if job.automatic
            && job.external_id.is_empty()
            && job.locked.is_empty()
            && let Some(id) = std::path::Path::new(&job.path)
                .file_stem()
                .and_then(|p| p.to_str())
                .and_then(super::super::harvest::private_flat_number)
            && let Some(data) = super::prepared(&job.library_id, &job.language, "av", &id).await
        {
            return Ok(Some(("av".into(), id, data)));
        }
        return super::super::harvest::private_movie(
            &job.path,
            &job.claim,
            &job.fields,
            &job.language,
        )
        .await;
    }
    if let Some(link) = mapping::lookup(job)? {
        let verified = job.automatic
            && job
                .identification
                .as_ref()
                .is_some_and(|i| !i["verified"].is_null());
        return link.collect(pool, job, verified).await.map(Some);
    }
    if let Some(link) = mapping::discover(pool, job).await? {
        let (provider, id, mut fields) = link.collect(pool, job, true).await?;
        fields["_identification"] = link.identity();
        return Ok(Some((provider, id, fields)));
    }
    if job.external_id.is_empty()
        && let (Some(provider), Some(id)) = (
            job.fields["_remember"]["provider"].as_str(),
            job.fields["_remember"]["id"].as_str(),
        )
        && (job.provider == "auto" || job.provider == provider)
        && valid_id(provider, id)
    {
        return collect_one(pool, job, provider, id, &job.series, &mut Vec::new()).await;
    }
    // An established Wikidata film uses its verified links, never a second
    // fuzzy title search that could add artwork from a different film.
    if !job.automatic
        || (job.provider == "wikidata"
            && !job.external_id.is_empty()
            && matches!(job.kind.as_str(), "movie" | "documentary")
            && job.season.is_empty()
            && job.episode.is_empty())
    {
        let mut hits = Vec::new();
        let result = collect_one(
            pool,
            job,
            &job.provider,
            &job.external_id,
            &job.series,
            &mut hits,
        )
        .await?;
        if matches!(job.provider.as_str(), "tmdb" | "bangumi" | "tvmaze") {
            unresolved.push((&job.provider, hits));
        }
        return Ok(result);
    }
    let subject = if job.kind == "anime"
        && job.tmdb_hint().is_none()
        && job.fields["mediaType"] != "movie"
        && string(&job.fields["groupId"]).is_empty()
        && !job.locked.iter().any(|key| key == "bangumiId")
    {
        job.fields["bangumiId"]
            .as_str()
            .filter(|id| valid_id("bangumi", id))
            .or_else(|| bangumi_hint(&job.path, &job.root))
    } else {
        None
    };
    let anibt = if let Some(id) = subject
        && let Ok(mut source) = Source::load(pool, "bangumi", &job.language, "tv".into()).await
    {
        set_batch(&mut source, job);
        source.anibt(id).await
    } else {
        None
    };
    // A title search for a sequel often returns Bangumi's first season.
    // An explicit series tag alone is not evidence of an episode crosswalk.
    if job.kind == "anime"
        && job.provider == "auto"
        && job.fields["mediaType"] != "movie"
        && job.season.parse::<u32>().is_ok_and(|s| s > 1)
        && string(&job.fields["groupId"]).is_empty()
        && string(&job.fields["bangumiId"]).is_empty()
        && let Some(id) = job.tmdb_hint()
    {
        match collect_one(pool, job, "tmdb", id, &job.series, &mut Vec::new()).await {
            Err(e) if e.code == ErrorCode::InvalidArgument => {
                return Ok(Some(("auto".into(), String::new(), json!({}))));
            }
            result => return result,
        }
    }
    let tv = kind(&job.kind, &job.season, &string(&job.fields["mediaType"])) == "tv";
    let mut result: Option<Collected> = None;
    let mut failures = Vec::new();
    let mut providers = vec!["tmdb"];
    if job.kind == "anime" || !string(&job.fields["bangumiId"]).is_empty() {
        providers.push("bangumi");
    }
    if subject.is_some() && job.provider == "auto" {
        providers = vec!["bangumi", "tmdb"];
    } else if tv {
        providers.push("tvmaze");
    }
    let anibt = anibt.as_ref();
    let request = |name| async move {
        let mapped = string(&job.fields["bangumiId"]);
        let existing = if name == job.provider {
            &job.external_id
        } else if name == "tmdb" && string(&job.fields["groupId"]).is_empty() {
            job.tmdb_hint().unwrap_or("")
        } else if name == "bangumi" {
            subject.unwrap_or(&mapped)
        } else {
            ""
        };
        let mut hits = Vec::new();
        let title = anibt
            .as_ref()
            .and_then(|data| data["original"].as_str())
            .filter(|s| name == "tmdb" && !s.is_empty())
            .unwrap_or(&job.series);
        let result = collect_one(pool, job, name, existing, title, &mut hits).await;
        (name, result, hits)
    };
    // Resolve an established identity before asking supplementary sources.
    // join_all preserves merge order even if the fastest source changes.
    let mut responses = Vec::new();
    if job.provider != "auto" {
        providers.retain(|p| *p != job.provider);
        let (name, response, _) = request(job.provider.as_str()).await;
        let Some(primary) = response? else {
            return Ok(None);
        };
        responses.push((name, Ok(Some(primary)), Vec::new()));
    }
    responses.extend(join_all(providers.into_iter().map(request)).await);
    for (name, response, hits) in responses {
        match response {
            Ok(Some((provider, id, mut data))) => {
                let name = provider.as_str();
                if name == "bangumi" {
                    data["bangumiId"] = json!(id);
                }
                if let Some((primary, _, fields)) = &mut result {
                    if name == "bangumi"
                        && (fields["_mappingConflict"] == true
                            || fields["_pendingBangumi"] == true
                            || (!string(&fields["bangumiId"]).is_empty()
                                && string(&fields["bangumiId"]) != id))
                    {
                        continue;
                    }
                    let previous = string(&fields["poster"]);
                    let allow_shift = job.kind == "anime"
                        && job.season == "1"
                        && string(&job.fields["groupId"]).is_empty()
                        && matches!(
                            (primary.as_str(), name),
                            ("bangumi", "tmdb") | ("tmdb", "bangumi")
                        );
                    if combine(fields, &data, name, &job.language, allow_shift) {
                        covers.extend([previous, string(&data["poster"])]);
                    }
                } else {
                    result = Some((provider, id, data));
                }
            }
            Ok(None) => unresolved.push((name, hits)),
            Err(e)
                if e.code == ErrorCode::InvalidArgument
                    && name == "tmdb"
                    && job.provider != "tmdb" =>
            {
                if result.is_none()
                    && !tv
                    && job.kind != "anime"
                    && string(&job.fields["bangumiId"]).is_empty()
                {
                    if allow_wikidata_movie(job) {
                        return wikidata_movie(pool, job).await;
                    }
                    return Ok(Some(("auto".into(), String::new(), json!({}))));
                }
            }
            Err(e) => failures.push(e.message.unwrap_or_default()),
        }
    }
    if let Some(data) = anibt {
        if let Some((provider, id, fields)) = &mut result {
            if provider == "bangumi" && subject == Some(id.as_str()) {
                for key in ["date", "original", "poster"] {
                    if string(&fields[key]).is_empty() {
                        fields[key] = data[key].clone();
                    }
                }
                fields["_anibt"] = data["_anibt"].clone();
                covers.push(string(&data["poster"]));
            }
        } else if job.provider == "auto"
            && let Some(id) = subject
        {
            return Ok(Some(("bangumi".into(), id.to_owned(), data.clone())));
        }
    }
    if result.is_none() && !failures.is_empty() {
        return Err(ConnectError::unavailable(failures.join("；")));
    }
    Ok(result)
}

async fn collect_one(
    pool: &db::Db,
    job: &Job,
    provider: &str,
    existing: &str,
    title: &str,
    hits: &mut Vec<Candidate>,
) -> Result<Option<Collected>> {
    let label = match provider {
        "tmdb" => "TMDB",
        "bangumi" => "Bangumi",
        "tvmaze" => "TVmaze",
        "wikidata" => "Wikidata",
        _ => "元数据来源",
    };
    // Only provider errors constructed locally are safe for the catalog.
    let context = |stage: &str, error: ConnectError| {
        let reason = error.message.as_deref().unwrap_or("来源不可用");
        ConnectError::new(error.code, format!("{label} {stage}失败，{reason}"))
    };
    let mut src = Source::load(
        pool,
        provider,
        &job.language,
        kind(&job.kind, &job.season, &string(&job.fields["mediaType"])),
    )
    .await
    .map_err(|e| context("读取配置", e))?;
    set_batch(&mut src, job);
    let mut localized = None;
    let id = match src
        .resolve(existing, title, &job.year, job.kind == "anime", hits)
        .await
    {
        Ok(Some(id)) => id,
        Ok(None)
            if provider == "tvmaze"
                && existing.is_empty()
                && hits.is_empty()
                && title == job.series
                && allow_wikidata_series(job) =>
        {
            let Some(work) = src
                .localized_series(pool, title, &job.year)
                .await
                .map_err(|e| context("核对中文剧名", e))?
            else {
                return Ok(None);
            };
            let id = work.candidate.external_id.clone();
            localized = Some(work);
            id
        }
        Ok(None)
            if provider == "tmdb"
                && existing.is_empty()
                && hits.is_empty()
                && title == job.series
                && allow_wikidata_movie(job) =>
        {
            return wikidata_movie(pool, job).await;
        }
        Ok(None) => return Ok(None),
        Err(error) => {
            // Never change a selected identity, reinterpret an ambiguous answer
            // or turn an outage into a permanent "no match".
            if provider == "tmdb"
                && existing.is_empty()
                && title == job.series
                && Source::transient(&error)
                && allow_wikidata_movie(job)
                && let Ok(Ok(Some(movie))) =
                    tokio::time::timeout(Duration::from_secs(10), wikidata_movie(pool, job)).await
            {
                return Ok(Some(movie));
            }
            return Err(context("搜索", error));
        }
    };
    let cached = if job.automatic
        && !job.force_refresh
        && job.episode.is_empty()
        && job.locked.is_empty()
        && job.kind == "movie"
    {
        super::prepared(&job.library_id, &job.language, provider, &id).await
    } else {
        None
    };
    let mut fields = if let Some(data) = cached {
        data
    } else {
        src.detail(
            &id,
            &job.season,
            &job.episode,
            &string(&job.fields["groupId"]),
        )
        .await
        .map_err(|e| context("读取详情", e))?
    };
    if let Some(work) = localized {
        work.apply(&mut fields, &job.language)
            .map_err(|e| context("核对剧集身份", e))?;
    }
    let mapped = string(&job.fields["bangumiId"]);
    let relations = if !job.automatic && src.name != "bangumi" && valid_id("bangumi", &mapped) {
        match Source::load(pool, "bangumi", &job.language, "tv".into()).await {
            Ok(mut secondary) => {
                set_batch(&mut secondary, job);
                if secondary
                    .supplement(&mapped, &job.season, &job.episode, &mut fields)
                    .await
                    .is_err()
                {
                    tracing::warn!("Bangumi 补充资料不可用或分集不唯一，保留主来源资料");
                }
                secondary.relations(pool, &mapped).await
            }
            Err(error) => Err(error),
        }
    } else {
        src.relations(pool, &id).await
    };
    if relations.is_err() {
        tracing::warn!("关联作品刷新失败，保留上次记录");
    }
    if src.collection(pool, &fields).await.is_err() {
        tracing::warn!("合集刷新失败，保留已有资料");
    }
    if src
        .guide(
            pool,
            &id,
            &job.season,
            &string(&job.fields["groupId"]),
            &fields,
        )
        .await
        .is_err()
    {
        tracing::warn!(provider=%src.name,"无法更新分集表，保留上次核对数据");
    }
    if job.kind == "anime"
        && job.automatic
        && provider == "tmdb"
        && string(&job.fields["groupId"]).is_empty()
        && !job.locked.iter().any(|s| s == "bangumiId")
    {
        mapping::supplement(pool, job, &id, &mut fields).await;
    }
    Ok(Some((provider.to_owned(), id, fields)))
}
