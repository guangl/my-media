-- Each probe uses catalog_subscription_identity. Two rows suffice to reject
-- ambiguous hard links, even when the same file is visible via several roots.
SELECT json_build_object(
 'index', q.ord-1,
 'path', c.path, 'fingerprint', c.fingerprint,
 'kind', CASE WHEN c.provider='av' OR l.provider='av' OR c.root LIKE '%/.private-video'
              THEN 'av' ELSE l.kind END,
 'season', c.season, 'episode', c.episode,
 'available', NOT l.retired AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
              AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
              AND l.kind IN ('movie','series') AND coalesce((
                SELECT true FROM mymedia.media_file f
                JOIN mymedia.edition e ON e.id=f.edition_id
                WHERE f.path=c.path AND e.media_id=c.id LIMIT 1),false),
 'organizing', c.note='等待入库整理' OR coalesce(a.result<>'已完成',r.source=c.root AND c.added_at>r.since,false),
 'video', coalesce(jsonb_typeof(c.media_info->'video')='string' AND btrim(c.media_info->>'video')<>''
              AND jsonb_typeof(c.media_info->'width')='number' AND c.media_info->'width'>'0'::jsonb
              AND jsonb_typeof(c.media_info->'height')='number' AND c.media_info->'height'>'0'::jsonb
              AND jsonb_typeof(c.media_info->'duration')='number' AND c.media_info->'duration'>'0'::jsonb,false),
 'audio', coalesce(jsonb_typeof(c.media_info->'audio')='array'
              AND jsonb_path_exists(c.media_info,'$.audio[*] ? (@.type() == "string" && @ != "")'),false),
 'scrape', CASE
              WHEN c.refresh_hold IS NOT NULL THEN c.refresh_hold
              WHEN c.refresh_failures>0 THEN 'failed'
              WHEN c.claim IS NOT NULL THEN 'running'
              WHEN c.note='已采集，部分资料待翻译' THEN 'translation'
              WHEN c.note IN ('已采集，分集资料待自动复查','已采集，分集资料待补全') THEN 'episode'
              WHEN c.force_refresh OR c.refresh_at<=now() OR c.refreshed_at IS NULL THEN 'queued'
              WHEN c.note<>'已采集' OR btrim(c.external_id)='' OR c.provider IN ('','local') THEN 'unconfirmed'
              WHEN NOT coalesce(labels.samples ?& ARRAY['title','summary'],false) THEN 'missing'
              WHEN l.kind='series' AND NOT (labels.samples ?& ARRAY['episodeTitle','episodeSummary']) THEN 'episode'
              WHEN labels.stale THEN 'translation'
              ELSE 'done' END,
 'language', l.language,
 'labels', coalesce(labels.samples,'{}'::jsonb),
 'target', coalesce(c.media_info->>'subtitleTarget'=l.language,false)
           OR (mymedia.subtitle_chinese(l.language) AND (
               coalesce(c.media_info->>'captionReview' IN ('hard','autoHard'),false)
               OR (NOT coalesce(c.media_info ? 'subtitleTarget',false) AND
                   (coalesce(c.media_info->>'chinese','')='yes' OR coalesce(c.media_info->>'sidecar','')='yes')))),
 'subtitles', j.status, 'translating', coalesce(j.translating,false)
)::text AS data
FROM unnest($1::text[]) WITH ORDINALITY AS q(prefix,ord)
CROSS JOIN LATERAL (
    SELECT * FROM mymedia.catalog c
    WHERE NOT c.removed
      AND split_part(c.fingerprint,':',1)=split_part(q.prefix,':',1)
      AND split_part(c.fingerprint,':',2)=split_part(q.prefix,':',2)
      AND starts_with(c.fingerprint,q.prefix)
      AND split_part(c.fingerprint,':',6) ~ '^-?[0-9]+$'
      AND split_part(c.fingerprint,':',7) ~ '^[0-9]+$'
    LIMIT 2
) c
JOIN mymedia.library l ON l.id=c.library_id
-- Untranslated source fallback can also carry a successful collection note.
-- Sample only display text, excluding original titles, credits and identifiers.
CROSS JOIN LATERAL (
    SELECT jsonb_object_agg(k,left(btrim(c.fields->>k),512)) AS samples,
           bool_or(c.fields->'_machine'->>k=c.fields->>k
                   AND c.fields->'_machineTarget'->>k IS DISTINCT FROM l.language) AS stale
    FROM unnest(ARRAY['title','summary','country','language','genres','status',
                      'seasonTitle','episodeTitle','episodeSummary']) k
    WHERE jsonb_typeof(c.fields->k)='string' AND btrim(c.fields->>k)<>''
      AND (l.kind='series' OR k NOT IN ('seasonTitle','episodeTitle','episodeSummary'))
) labels
LEFT JOIN mymedia.organize_rule r ON r.library_id=c.library_id
LEFT JOIN LATERAL (
    SELECT result FROM mymedia.organize_attempt
    WHERE item_id=c.id AND fingerprint=c.fingerprint LIMIT 1
) a ON true
LEFT JOIN LATERAL (
    SELECT CASE WHEN status='queued' AND auto_fill AND NOT review AND retry_at>now()
                THEN 'retrying' ELSE status END AS status,
           stage LIKE '%翻译%' OR stage LIKE '%校对%' OR detail LIKE '%翻译%' AS translating
    FROM mymedia.subtitle_job
    WHERE item_id=c.id AND version=c.fingerprint AND language=l.language LIMIT 1
) j ON true
