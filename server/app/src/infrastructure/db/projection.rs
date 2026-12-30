//! Render a module's projection over trusted field references. Runtime input
//! is always supplied separately as bind parameters.
use super::condition::{Expr, expr};
use media_organizer_core::duplicates::{self, Field};
use metadata_core::catalog as rules;
use metadata_providers::refresh::translation;

pub(super) fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}
fn list(values: &[&str]) -> String {
    values
        .iter()
        .map(|v| literal(v))
        .collect::<Vec<_>>()
        .join(",")
}
fn choose(flag: Expr, yes: String, no: String) -> String {
    format!("CASE WHEN {} THEN {yes} ELSE {no} END", flag.0)
}
fn first(a: String, b: String) -> String {
    format!("coalesce({a},{b})")
}
fn columns(fields: &[Field]) -> String {
    fields
        .iter()
        .map(|f| match f {
            Field::Digest => "digest",
            Field::Series => "series",
            Field::Year => "year",
            Field::Season => "season",
            Field::Episode => "episode",
            Field::Cut => "manual_cut",
        })
        .collect::<Vec<_>>()
        .join(",")
}
fn token(key: &str) -> String {
    let (op, alias) = key.split_once(':').unwrap_or((key, ""));
    assert!(alias.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
    let prefix = if alias.is_empty() {
        String::new()
    } else {
        format!("{alias}.")
    };
    let p = &prefix;
    let guide = literal(rules::GUIDE);
    let subject = literal(rules::SUBJECT);
    let private = literal(rules::PRIVATE);
    let tag = format!("substring({p}path from {})", literal(rules::TAG));
    let direct = || expr(&format!("{p}provider={subject}"));
    let linked = || expr(&format!("{p}provider={guide}"));
    match op {
        "await_title" => literal(media_organizer_core::naming::AWAIT_TITLE),
        "intake_ready" => format!("({p}refreshed_at IS NOT NULL AND (starts_with({p}note,'已采集') OR {p}note={}))",literal(metadata_core::harvest::APPLIED)),
        "pending_intake" => literal(media_organizer_core::PENDING_INTAKE),
        "applied" => literal(metadata_core::harvest::APPLIED),
        // A future refresh normally means success. A translation retry stays
        // queued without incrementing provider failures or disabling subtitles.
        "metadata_status" => format!("CASE WHEN status='done' AND note={} THEN 'queued' ELSE status END",literal(translation::PENDING)),
        "pending_translation" => literal(translation::PENDING),
        "harvesting" => literal(metadata_core::harvest::ACTIVE),
        "inspection_detail" => media_probe_core::diagnostics::task_detail(
            expr("status='failed'"),expr("retry_at IS NOT NULL"),
            |suffix|format!("finding_count||{}",literal(suffix)),literal,choose),
        "movie_kind" => literal(rules::MOVIE_KIND),
        "series_prefix" => literal(rules::SERIES_PREFIX),
        "legacy_series_prefix" => literal(rules::LEGACY_SERIES_PREFIX),
        "canonical_series" => rules::SERIES_ALIASES.iter().rev().fold("normalized".into(), |fallback,(from,to)| {
            choose(expr(&format!("normalized={}",literal(from))),literal(to),fallback)
        }),
        "sync_refresh" => rules::sync_refresh(
            expr("c.meta_automatic"), expr("cardinality(c.locked)<>0"), expr("coalesce(c.meta_group_id,'')<>''"),
            match alias { "changed"=>true.into(), "linked"=>false.into(), _=>panic!("unknown refresh reason") }
        ).0,
        "unique_link" => rules::unique_link(expr("bool_and(i.bangumi_episode IS NULL)"),expr("count(*)=1")).0,
        "quality_scope" => {
            let excluded = list(subscription_core::EXCLUDED_PROVIDERS);
            subscription_core::quality_scope(expr(&format!("l.provider NOT IN ({excluded})")),expr(&format!("c.provider NOT IN ({excluded})"))).0
        }
        "priority_kind" => literal(subscription_core::FIRST_KIND),
        "exact_key" => columns(duplicates::EXACT),
        "related_key" => columns(duplicates::RELATED),
        "related_label" => columns(duplicates::LABEL),
        "exact_file" => duplicates::exact(expr("digest IS NOT NULL"), expr("muted")).0,
        "related_file" => duplicates::related(expr("series<>''"), expr("muted")).0,
        "versions" => duplicates::versions(expr("count(*)>1"), expr("count(DISTINCT digest)>1"), expr("count(digest)<count(*)")).0,
        "sample_pair" => duplicates::sample(expr("a.muted"), expr("b.muted"), expr("a.manual_cut IS NOT DISTINCT FROM b.manual_cut"), expr("a.digest IS NULL"), expr("a.digest IS DISTINCT FROM b.digest")).0,
        "duplicate_limit" => duplicates::PAGE_SIZE.to_string(),
        "sample_duration" => duplicates::SAMPLE_SECONDS.to_string(),
        "automatic_provider" => literal(rules::AUTO),
        "available" => list(subtitle_core::eligibility::AVAILABLE),
        "missing" => literal(subtitle_core::eligibility::MISSING),
        "ended" => list(rules::ENDED),
        "ongoing" => list(rules::ONGOING),
        "rating_score" | "rating_votes" => {
            let (key, field) = if op == "rating_votes" { ("votes", "meta_votes") } else { ("score", "meta_rating") };
            rules::rating(expr("requested.source IS NULL"), expr("requested.source=c.provider"), format!("nullif(rating.{key},'')"), format!("c.{field}"), choose, first, "NULL".to_owned())
        }
        "segment_ids" => rules::SEGMENT_SOURCES
            .iter()
            .map(|key| {
                assert!(key.bytes().all(|b| b.is_ascii_alphanumeric()));
                let provider = literal(key);
                let value = rules::source_id(expr(&format!("c.provider={provider}")), "c.external_id".into(), format!("(SELECT external_id FROM mymedia.catalog_identifier WHERE item_id=c.id AND provider={provider})"), choose);
                format!("coalesce({value},'') AS {key}")
            })
            .collect::<Vec<_>>()
            .join(","),
        "caption" => super::subtitle_filters::caption_state(),
        "tag" => tag,
        "id" => rules::work_key(format!("{p}library_id::text||{}||{tag}", literal(rules::WORK_PREFIX)), format!("mymedia.work_key({p}library_id,{p}series,{p}year,{p}id)"), first),
        "subject" => format!("nullif({},'')", rules::subject(direct(), format!("{p}external_id"), format!("{p}meta_bangumi_id"), choose)),
        "mapping" => rules::guide_mapping(direct(), format!("{p}season"), format!("coalesce({p}meta_group_id,'')"), choose),
        "card_mapping" => rules::guide_mapping(direct(), format!("{p}season"), format!("{p}mapping"), choose),
        "part" => choose(rules::collection(linked(), expr(&format!("{p}external_id<>''"))), format!("{guide}||':'||{p}external_id"), format!("'file:'||{p}id::text")),
        "set" => choose(rules::collection(linked(), expr(&format!("{p}external_id={p}meta_set_movie"))), format!("{p}meta_set_id"), "NULL".into()),
        "private_series" => choose(expr(&format!("{p}provider={private}")), format!("nullif(btrim({p}meta_movie_series),'')"), "NULL".into()),
        "guide" => guide,
        "guide_kind" => literal(rules::GUIDE_KIND),
        "default_mapping" => literal(rules::GUIDE_MAPPING),
        "air_season" => rules::AIR_SEASON.to_string(),
        "archive_kind" => literal(rules::ARCHIVE_KIND),
        "premiere_episode" => rules::PREMIERE_EPISODE.to_string(),
        "private" => private,
        "ratings" => literal(rules::RATING_SOURCE),
        "rating_locks" => list(rules::RATING_LOCKS),
        "rating_id" => literal(rules::RATING_ID),
        "person_id" => literal(rules::PERSON_ID),
        "correctable" => list(rules::CORRECTABLE),
        "copy" => list(rules::COPY_ON_CORRECTION),
        "anchor" => {
            rules::anchor(
                expr(&format!("provider={guide}")),
                expr(&format!("meta_bangumi_id ~ {}", literal(rules::SUBJECT_ID))),
                expr(&format!("season IN ({})", rules::ANCHOR_OFFSETS.iter().map(|n| format!("($2+({n}))::text")).collect::<Vec<_>>().join(","))),
                expr(&format!("episode ~ {}", literal(rules::EPISODE_ID))),
                expr("coalesce(meta_group_id,'')<>''"),
                expr("meta_inferred_chapter IS NOT NULL"),
            )
            .0
        }
        "target" => {
            let (table, id) = match alias {
                "episode" => ("episode_target", "bangumi_episode"),
                "subject" => ("subject_target", "bangumi"),
                _ => panic!("unknown target"),
            };
            // A constant also makes the selectivity of non-primary targets
            // visible to PostgreSQL when a large batch needs reverse lookups.
            let first = rules::FIRST_TARGET;
            rules::unique_target(
                expr(&format!("t.position={first}")),
                expr(&format!("EXISTS(SELECT FROM mymedia.{table} b WHERE b.{id}=t.{id} AND b.position<>{first})")),
            ).0
        }
        "mapped" => {
            rules::Mapping {
                guide: linked(),
                grouped: expr("card.mapping<>''"),
                linked: expr("i.bangumi_episode IS NOT NULL"),
                verified: expr("i.verified_tmdb_id IS NOT NULL"),
                verified_id: expr("i.verified_tmdb_id::text=card.external_id"),
                same_target: expr("i.verified_kind IS NOT DISTINCT FROM t.kind AND i.verified_tmdb_id IS NOT DISTINCT FROM t.tmdb_id AND i.verified_season IS NOT DISTINCT FROM t.season AND i.verified_episode IS NOT DISTINCT FROM t.episode"),
                television: expr(&format!("t.kind={}", literal(rules::GUIDE_KIND))),
                same_id: expr("t.tmdb_id::text=card.external_id"),
                same_tag: expr(&format!("coalesce({tag},c.meta_tmdb_hint,card.external_id)=card.external_id")),
                same_air: expr("c.episode_air_date=i.air"),
            }
            .applicable()
            .0
        }
        "revisit" => {
            let present = |field: &str| expr(&format!("coalesce(c.meta_{field},'') ~ '[^[:space:]]'"));
            rules::Revisit {
                anime: expr(&format!("l.kind={}", literal(rules::ARCHIVE_KIND))),
                guide: linked(),
                automatic: expr("c.meta_automatic"),
                regular: expr("c.season NOT IN ('','0')"),
                numbered: expr("c.episode<>''"),
                locked: expr("cardinality(c.locked)<>0"),
                title: present("episode_title"),
                summary: present("episode_summary"),
                still: present("still"),
                grouped: expr("coalesce(c.meta_group_id,'')<>''"),
                linked: expr("coalesce(c.meta_bangumi_id,'')<>''"),
                premiere: expr("candidate.premiere"),
            }
            .eligible()
            .0
        }
        "reverse" => format!("CASE relation {} ELSE {} END", rules::REVERSE_LINKS.iter().map(|(a, b)| format!("WHEN {} THEN {}", literal(a), literal(b))).collect::<Vec<_>>().join(" "), literal(rules::OTHER_LINK)),
        "movie_link" => rules::movie_link(expr("l.kind='movie'"), expr(&format!("link.relation={}", literal(rules::THEATRICAL)))).0,
        "stem" => literal(rules::STEM),
        "watch_kinds" => list(rules::WATCH_KINDS),
        "primary" => rules::primary(expr("c.id=a.id"), expr("c.library_id=a.library_id"), expr("a.series<>''"), expr("c.series=a.series")).0,
        "candidate" => {
            rules::watch_candidate(
                expr(&token("primary")),
                expr("c.provider=a.provider AND c.external_id=a.external_id"),
                expr("a.external_id<>''"),
                expr("c.episode<>''"),
                expr("a.series<>''"),
                expr("link.id IS NOT NULL"),
                expr(&format!("length(a.stem)>=2 AND ({})", rules::MOVIE_PREFIXES.iter().map(|s| format!("starts_with(lower(coalesce(nullif(c.series,''),c.meta_title)),{}||a.stem)", literal(s))).collect::<Vec<_>>().join(" OR "))),
            )
            .0
        }
        _ => panic!("unrecognized projection {key}"),
    }
}
pub(crate) fn render(mut template: &str) -> String {
    let mut out = String::with_capacity(template.len());
    while let Some((text, rest)) = template.split_once("@{") {
        let (key, tail) = rest.split_once('}').expect("unterminated field");
        out.push_str(text);
        out.push_str(&token(key));
        template = tail;
    }
    out.push_str(template);
    out
}
