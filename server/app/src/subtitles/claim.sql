WITH gate AS MATERIALIZED (SELECT mymedia.in_window('subtitle') AND mymedia.work_claim('subtitle',$1) locked),
 pick AS (
 SELECT j.item_id,l.language,
   j.auto_fill AND (j.language<>l.language OR (j.timing_source IS NOT NULL
     AND c.media_info->>'subtitleTarget' IS DISTINCT FROM l.language)) AS restart,
   CASE WHEN j.timing_source IS NOT NULL AND j.language=l.language AND j.version=c.fingerprint
      AND NOT c.removed AND mymedia.subtitle_timing(j.timing_source,j.auto_fill,j.review,
        l.provider='av' OR c.provider='av' OR c.root LIKE '%/.private-video',c.media_info,l.language)
     THEN j.timing_source END AS timing_source
 FROM mymedia.subtitle_job j
 JOIN mymedia.catalog c ON c.id=j.item_id JOIN mymedia.library l ON l.id=c.library_id
 CROSS JOIN gate
 WHERE gate.locked AND mymedia.dependencies_ready(j.item_id,'subtitle')
 AND (c.removed OR NOT c.root=ANY(l.unavailable))
 -- The move and the task version are committed together before intake releases the item.
 AND (c.removed OR c.note<>'等待入库整理')
 -- Allow a pending rescan to detect existing tracks in the newly selected language.
 AND NOT (j.auto_fill AND j.language<>'' AND j.language<>l.language AND l.dirty_at IS NOT NULL)
 AND NOT ((j.review OR j.auto_fill) AND j.priority<=0 AND EXISTS (
    SELECT FROM mymedia.scan sc
    WHERE sc.library_id=c.library_id AND sc.status='running' AND sc.expires>now()))
 AND j.status='queued' AND (j.retry_at IS NULL OR j.retry_at<=now())
 ORDER BY j.priority DESC,j.updated,j.item_id LIMIT 1 FOR UPDATE OF j SKIP LOCKED
), claimed AS (
 UPDATE mymedia.subtitle_job j SET status='running',lease=gen_random_uuid(),
 attempt=CASE WHEN pick.restart THEN 1 ELSE j.attempt+1 END,
 failures=CASE WHEN pick.restart THEN 0 ELSE j.failures END,
 language=CASE WHEN j.auto_fill OR j.language='' THEN pick.language ELSE j.language END,
 review=CASE WHEN pick.restart AND j.language<>'' THEN mymedia.subtitle_chinese(pick.language) ELSE j.review END,
 digest=CASE WHEN (j.language='' OR j.language=pick.language)
              AND (j.timing_source IS NULL OR pick.timing_source IS NOT NULL) THEN j.digest END,
 timing_source=pick.timing_source,
 updated=now(),stage='核对版本',detail='' FROM pick WHERE pick.item_id=j.item_id RETURNING j.*
)
SELECT json_build_object('item_id',j.item_id,'review',j.review,'auto_fill',j.auto_fill,'lease',j.lease,'version',j.version,'digest',j.digest,
 'reserved_identity',CASE WHEN j.digest IS NOT NULL THEN j.archive_identity END,
 'language',j.language,'generated',f.media_info->'generatedSubtitle','timing_source',j.timing_source,
 'private',l.provider='av' OR c.provider='av' OR c.root LIKE '%/.private-video',
 'kind',l.kind,
 'covered',NOT c.removed AND c.fingerprint=j.version
           AND coalesce(c.media_info->>'subtitleTarget'=l.language,false),
 'file_id',coalesce((SELECT mf.id::text FROM mymedia.edition e JOIN mymedia.media_file mf ON mf.edition_id=e.id WHERE e.media_id=j.item_id AND mf.path=c.path),''),
 'root',coalesce(f.root,''),'path',coalesce(f.path,''),
 'duration',coalesce((f.media_info->>'duration')::float8,0))::text data
FROM claimed j JOIN mymedia.catalog c ON c.id=j.item_id JOIN mymedia.library l ON l.id=c.library_id
LEFT JOIN mymedia.review_file f ON f.id=j.item_id AND f.fingerprint=j.version AND j.language=l.language
 AND mymedia.subtitle_needed(f.media_info,l.language,j.auto_fill,j.review,
                              j.digest IS NOT NULL OR j.timing_source IS NOT NULL)
 AND f.problem=''
