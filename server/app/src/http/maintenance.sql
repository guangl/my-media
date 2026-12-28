SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,l.kind,
 c.episode_air_date::text air,c.meta_episode_title title,c.meta_episode_summary summary,
 c.meta_still still,i.bangumi_episode,t.kind target_kind,t.tmdb_id::text mapped,
 c.meta_episode_fallback AS fallback,c.note,c.meta_tmdb_hint hint,@{tag:c} tag,
 i.verified_kind,i.verified_tmdb_id,i.verified_season,i.verified_episode,
 t.tmdb_id,t.season target_season,t.episode target_episode,
 min(c.season) FILTER (WHERE c.episode<>'' AND c.season<>'') OVER w AS first_season,
 max(c.season) FILTER (WHERE c.episode<>'' AND c.season<>'') OVER w AS last_season
FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
LEFT JOIN mymedia.episode_target t ON t.bangumi_episode=i.bangumi_episode AND @{target:episode}
WHERE NOT c.removed AND NOT l.retired
WINDOW w AS (PARTITION BY c.library_id,c.series,c.provider,c.external_id,c.episode_air_date,c.meta_episode_title)
ORDER BY c.series,c.season,c.episode,c.id
