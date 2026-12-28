-- Match the work identity used in catalog/series.sql and the version groups
-- in catalog/versions. Resolve both sides again when executing the preview.
WITH candidates AS NOT MATERIALIZED (
 SELECT c.*, CASE $3::text
   WHEN 'work' THEN coalesce(c.library_id::text||'/tmdb-'||substring(c.path from '(?i)\[tmdbid=([0-9]+)\]'),
                              mymedia.work_key(c.library_id,c.series,c.year,c.id))
   WHEN 'episode' THEN mymedia.cut_key(c.library_id,c.path,c.manual_cut)
 END AS scope_key,
 CASE WHEN $4 THEN mymedia.work_key(c.library_id,c.series,c.year,c.id) END AS detail_key
 FROM mymedia.catalog c WHERE c.library_id=$1::uuid AND NOT c.removed
), selected AS (
 SELECT DISTINCT ON (c.id) c.* FROM candidates c JOIN jsonb_to_recordset($2::jsonb) q(id uuid,revision bigint)
 USING(id,revision)
 WHERE ($3<>'intake' OR (note='等待入库整理' AND NOT EXISTS(SELECT FROM mymedia.organize_rule WHERE library_id=c.library_id)))
), expanded AS (
 SELECT * FROM selected WHERE $3 NOT IN ('work','episode')
 UNION ALL
 SELECT * FROM candidates WHERE $3 IN ('work','episode')
 AND scope_key IN (SELECT scope_key FROM selected)
), targets AS (
 SELECT c.*,l.roots,l.naming,l.unavailable,
 CASE WHEN c.provider='av' OR l.provider='av' THEN 'av' ELSE l.kind END AS library_kind FROM expanded c
 JOIN mymedia.library l ON l.id=c.library_id AND NOT l.retired
 WHERE (SELECT count(*) FROM selected)=jsonb_array_length($2::jsonb)
 ORDER BY c.id LIMIT 1001
)
-- Check each group in both directions, even when several anchors are selected.
-- Run before the target limit so a conflicting sibling cannot be truncated.
SELECT json_build_object('scope_conflict', $4 AND (
 EXISTS(SELECT FROM candidates c JOIN selected s USING(scope_key) WHERE c.detail_key<>s.detail_key)
 OR EXISTS(SELECT FROM candidates c JOIN selected s USING(detail_key) WHERE c.scope_key<>s.scope_key)
), 'id',id,'root',root,'roots',roots,'path',path,'fingerprint',fingerprint,
 'preserve_stem',provider='av',
 'subscription',json_build_object('kind',library_kind,'provider',provider,'external_id',external_id,
     'bangumi',coalesce(fields->>'bangumiId',''),'tmdb',coalesce(fields->>'_tmdbHint','')),
 'title',CASE WHEN naming LIKE '{flat}%' AND episode<>'' AND series<>'' THEN series ELSE coalesce(nullif(fields->>'title',''),series) END,'year',year,'season',season,'episode',episode,
 'tracks',media_info->'tracks','naming',naming,'quality',coalesce(media_info->>'resolution',''),
 'valid',root=ANY(roots) AND NOT root=ANY(unavailable) AND NOT held AND missing_since IS NULL)::text AS data FROM targets ORDER BY path
