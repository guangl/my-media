-- Each probe uses catalog_subscription_identity. Two rows suffice to reject
-- ambiguous hard links, even when the same file is visible via several roots.
SELECT q.ord AS index, c.id AS item_id, c.meta_poster AS poster, c.path, c.fingerprint,
 l.kind,l.provider library_provider,c.provider,c.season,c.episode,l.retired,c.held,c.problem,
 c.missing_since IS NULL AS present,c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable) AS mounted,
 -- Bound each receipt to a path lookup. An EXISTS subplan can hash the entire library.
 COALESCE((SELECT true FROM mymedia.media_file f JOIN mymedia.edition e ON e.id=f.edition_id
           WHERE f.path=c.path AND e.media_id=c.id LIMIT 1), false) AS linked,
 c.note,a.result AS attempt,r.source=c.root AND c.added_at>r.since AS incoming,
 c.probe_video codec,c.probe_width AS width,c.probe_height AS height,c.probe_duration AS duration,c.probe_audio AS audio,
 c.refresh_hold,c.refresh_failures,c.claim IS NOT NULL AS claimed,c.force_refresh,c.refresh_at<=now() AS due,
 c.refreshed_at IS NOT NULL AS fresh,c.external_id,
 l.language,c.meta_title,c.meta_summary,c.meta_country,c.meta_language,c.meta_genres,c.meta_status,
 c.meta_season_title,c.meta_episode_title,c.meta_episode_summary,labels.other_fields,labels.other_texts,
 c.probe_subtitle_target AS subtitle_target,c.probe_caption_review AS caption_review,
 c.probe_chinese AS chinese,c.probe_sidecar AS sidecar,j.status AS subtitles,j.auto_fill,j.review,j.retry_at>now() AS waiting,j.stage,j.detail
FROM (VALUES ($1::text, $2::integer)) AS q(prefix,ord)
CROSS JOIN LATERAL (
    SELECT * FROM mymedia.catalog_item c
    WHERE NOT c.removed
      AND split_part(c.fingerprint,':',1)=split_part(q.prefix,':',1)
      AND split_part(c.fingerprint,':',2)=split_part(q.prefix,':',2)
      AND starts_with(c.fingerprint,q.prefix)
      AND split_part(c.fingerprint,':',6) ~ '^-?[0-9]+$'
      AND split_part(c.fingerprint,':',7) ~ '^[0-9]+$'
    LIMIT 2
) c
JOIN mymedia.library l ON l.id=c.library_id
CROSS JOIN LATERAL (
 SELECT array_agg(t.field ORDER BY t.field) other_fields,array_agg(t.translated ORDER BY t.field) other_texts
 FROM mymedia.catalog_translation t WHERE t.item_id=c.id AND t.target_language IS DISTINCT FROM l.language
) labels
LEFT JOIN mymedia.organize_rule r ON r.library_id=c.library_id
LEFT JOIN LATERAL (
    SELECT result FROM mymedia.organize_attempt
    WHERE item_id=c.id AND fingerprint=c.fingerprint LIMIT 1
) a ON true
LEFT JOIN mymedia.subtitle_job j ON j.item_id=c.id AND j.version=c.fingerprint AND j.language=l.language
