-- Match the work identity used in catalog/series.sql and the version groups
-- in catalog/versions. Resolve both sides again when executing the preview.
WITH requested(id,revision) AS (VALUES ($4::uuid, $5::bigint)), candidates AS NOT MATERIALIZED (
 SELECT c.*, CASE $2::text
   WHEN 'work' THEN @{id:c}
   WHEN 'episode' THEN mymedia.cut_key(c.library_id,c.path,c.manual_cut)
 END AS scope_key,
 CASE WHEN $3 THEN mymedia.work_key(c.library_id,c.series,c.year,c.id) END AS detail_key
 FROM mymedia.catalog_item c WHERE c.library_id=$1::uuid AND NOT c.removed
), selected AS (
 SELECT DISTINCT ON (c.id) c.* FROM candidates c JOIN requested q
 USING(id,revision)
 WHERE ($2<>'intake' OR (
    (note=@{pending_intake} OR (c.claim IS NULL AND @{intake_ready:c}
      AND EXISTS(SELECT FROM mymedia.organize_attempt a WHERE a.item_id=c.id
                 AND a.fingerprint=c.fingerprint AND a.result=@{await_title})))
    AND NOT EXISTS(SELECT FROM mymedia.organize_rule WHERE library_id=c.library_id)))
), expanded AS (
 SELECT * FROM selected WHERE $2 NOT IN ('work','episode')
 UNION ALL
 SELECT * FROM candidates WHERE $2 IN ('work','episode')
 AND scope_key IN (SELECT scope_key FROM selected)
), targets AS (
 SELECT c.*,l.roots,l.naming,l.unavailable,l.language AS library_language,
 l.kind AS library_kind,l.provider AS library_provider FROM expanded c
 JOIN mymedia.library l ON l.id=c.library_id AND NOT l.retired
 WHERE (SELECT count(*) FROM selected)=(SELECT count(*) FROM requested)
 ORDER BY c.id LIMIT 1001
)
-- Check each group in both directions, even when several anchors are selected.
-- Run before the target limit so a conflicting sibling cannot be truncated.
SELECT $3 AND (
 EXISTS(SELECT FROM candidates c JOIN selected s USING(scope_key) WHERE c.detail_key<>s.detail_key)
 OR EXISTS(SELECT FROM candidates c JOIN selected s USING(detail_key) WHERE c.scope_key<>s.scope_key)
) AS scope_conflict,
 id, root, roots, path, fingerprint, library_provider,
 library_kind AS kind,provider,external_id,coalesce(meta_bangumi_id,'') AS bangumi,coalesce(meta_tmdb_hint,'') AS tmdb,
 series,meta_title AS title,library_language,
 year, season, episode, has_tracks, naming,
 coalesce(probe_resolution,'') AS quality,
 root=ANY(roots) AND NOT root=ANY(unavailable) AND NOT held AND missing_since IS NULL AS valid FROM targets ORDER BY path
