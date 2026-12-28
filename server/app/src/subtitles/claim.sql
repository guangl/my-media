WITH gate AS MATERIALIZED (SELECT mymedia.in_window('subtitle') AND mymedia.work_claim('subtitle',$1) locked),
 pick AS (
 SELECT j.item_id,l.language,
   {{restart}} AS restart,
   CASE WHEN j.timing_source IS NOT NULL AND j.language=l.language AND j.version=c.fingerprint
      AND NOT c.removed AND {{timing|j.timing_source|j.auto_fill|j.review|c|c.probe|l.language}}
     THEN j.timing_source END AS timing_source
 FROM mymedia.subtitle_job j
 JOIN mymedia.catalog_item c ON c.id=j.item_id JOIN mymedia.library l ON l.id=c.library_id
 CROSS JOIN gate
 WHERE gate.locked AND mymedia.dependencies_ready(j.item_id,'subtitle')
 AND (c.removed OR NOT c.root=ANY(l.unavailable))
 -- The move and the task version are committed together before intake releases the item.
 AND (c.removed OR c.note<>{{pending_intake}})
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
 review=CASE WHEN pick.restart AND j.language<>'' THEN {{chinese|pick.language}} ELSE j.review END,
 digest=CASE WHEN (j.language='' OR j.language=pick.language)
              AND (j.timing_source IS NULL OR pick.timing_source IS NOT NULL) THEN j.digest END,
 timing_source=pick.timing_source,
 updated=now(),stage={{verify_stage}},detail='' FROM pick WHERE pick.item_id=j.item_id RETURNING j.*
)
SELECT j.item_id, j.review, j.auto_fill, j.lease, j.version, j.digest,
 CASE WHEN j.digest IS NOT NULL THEN j.archive_identity END AS reserved_identity, j.language,
 f.id AS receipt_id,f.receipt_tag,f.generated_subtitle_digest AS receipt_digest,f.receipt_timing,
 j.timing_source, {{private|c}} AS private, l.kind,
 NOT c.removed AND c.fingerprint=j.version
           AND coalesce(c.probe_subtitle_target=l.language,false) AS covered,
 coalesce((SELECT mf.id::text FROM mymedia.edition e JOIN mymedia.media_file mf ON mf.edition_id=e.id WHERE e.media_id=j.item_id AND mf.path=c.path),'') AS file_id,
 coalesce(f.root,'') AS root, coalesce(f.path,'') AS path,
 coalesce(f.probe_duration,0) AS duration
FROM claimed j JOIN mymedia.catalog_item c ON c.id=j.item_id JOIN mymedia.library l ON l.id=c.library_id
LEFT JOIN mymedia.review_file f ON f.id=j.item_id AND f.fingerprint=j.version AND j.language=l.language
 AND {{needed|f.probe|l.language|j.auto_fill|j.review|j.digest IS NOT NULL OR j.timing_source IS NOT NULL}}
 AND f.problem=''
