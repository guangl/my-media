-- A sidecar-only rescan can revisit an automatic job but cannot convert a
-- historical file or a manual review into an automatic translation.
WITH files AS (
 SELECT f.id,f.fingerprint,f.media_info,l.language,
        l.provider='av' OR c.provider='av' OR f.root LIKE '%/.private-video' AS private,
        coalesce(f.media_info->>'subtitleTarget'=l.language,false) AS covered,
        CASE WHEN NOT $7 AND b.arrival IS TRUE AND b.previous_fp IS NULL AND old.item_id IS NULL
             THEN b.timing_source END AS source,
        CASE WHEN $7 OR b.previous_fp IS NOT NULL THEN coalesce(old.auto_fill,false)
             ELSE b.arrival IS TRUE AND sc.trigger_kind IN ('event','reconcile','cron') END AS intake
 FROM jsonb_to_recordset($4::jsonb) b(path text,arrival boolean,previous_fp text,timing_source text)
 JOIN mymedia.review_file f ON f.library_id=$2::uuid AND f.path=b.path
 JOIN mymedia.catalog c ON c.id=f.id
 JOIN mymedia.library l ON l.id=f.library_id
 JOIN mymedia.scan sc ON sc.library_id=l.id AND sc.id=$1::uuid
 LEFT JOIN mymedia.subtitle_job old ON old.item_id=f.id
 WHERE f.root=$3 AND f.problem='' AND (NOT $7 OR
       (old.auto_fill AND old.version=f.fingerprint AND old.status NOT IN ('paused','cancelled','running')))
), policies AS (
 SELECT *, intake AND CASE WHEN private THEN $6 ELSE $5 END AS automatic
 FROM files
), decisions AS (
 SELECT *,CASE WHEN mymedia.subtitle_timing(source,automatic,false,private,media_info,language)
               THEN source END AS timing_source
 FROM policies
)
-- Only a fresh, explicitly identified SRT needs timing work. Other covered
-- arrivals still retain ownership for a lost track or a later language change.
INSERT INTO mymedia.subtitle_job AS j(item_id,version,status,review,auto_fill,language,detail,timing_source)
SELECT id,fingerprint,CASE WHEN covered AND timing_source IS NULL THEN 'done' ELSE 'queued' END,
       NOT covered AND mymedia.subtitle_chinese(language),automatic,language,
       CASE WHEN covered AND timing_source IS NULL THEN '已有目标字幕' ELSE '' END,timing_source
FROM decisions
WHERE (automatic AND covered) OR
      ((automatic OR (NOT $7 AND NOT private AND mymedia.subtitle_chinese(language)))
        AND mymedia.subtitle_needed(media_info,language,automatic,true))
ORDER BY id ON CONFLICT(item_id) DO UPDATE SET
  status=excluded.status,review=excluded.review,auto_fill=excluded.auto_fill,language=excluded.language,
  retry_at=NULL,failures=0,version=excluded.version,updated=now(),lease=NULL,stage='',detail=excluded.detail,
  digest=NULL,archive_identity=NULL,reserved_rejections=NULL,timing_source=excluded.timing_source,attempt=0,progress=0
WHERE (NOT $7 AND j.version<>excluded.version)
   OR (j.auto_fill AND excluded.auto_fill AND j.status NOT IN ('paused','cancelled','running')
       AND (j.language<>excluded.language
          OR ($7 AND excluded.status='queued' AND (j.status IN ('done','failed') OR j.timing_source IS NOT NULL))
          OR ($7 AND excluded.status='done' AND j.status IN ('queued','failed')
              AND j.digest IS NULL AND j.timing_source IS NULL)))
