WITH gate AS MATERIALIZED (SELECT mymedia.in_window('subtitle') AND mymedia.work_claim('subtitle',$1) locked),
 pick AS (
 SELECT item_id FROM mymedia.subtitle_job,gate WHERE gate.locked AND mymedia.dependencies_ready(subtitle_job.item_id,'subtitle')
 AND NOT EXISTS (SELECT FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
                 WHERE c.id=subtitle_job.item_id AND NOT c.removed AND c.root=ANY(l.unavailable))
 -- Intake may change the path without changing the fingerprint.
 AND NOT (auto_fill AND EXISTS (
    SELECT FROM mymedia.catalog c WHERE c.id=subtitle_job.item_id
    AND c.fingerprint=subtitle_job.version AND NOT c.removed AND c.note='等待入库整理'))
 -- Queue frame sampling behind the same library's initial disk reads.
 AND NOT (review AND priority<=0 AND EXISTS (
    SELECT FROM mymedia.scan sc JOIN mymedia.catalog f ON f.library_id=sc.library_id
    WHERE f.id=subtitle_job.item_id AND sc.status='running' AND sc.expires>now()))
 AND status='queued' AND (retry_at IS NULL OR retry_at<=now())
 ORDER BY priority DESC,updated,item_id LIMIT 1 FOR UPDATE OF subtitle_job SKIP LOCKED
), claimed AS (
 UPDATE mymedia.subtitle_job j SET status='running',lease=gen_random_uuid(),attempt=attempt+1,
 updated=now(),stage='核对版本',detail='' FROM pick WHERE pick.item_id=j.item_id RETURNING j.*
)
SELECT json_build_object('review',j.review,'auto_fill',j.auto_fill,'lease',j.lease,'version',j.version,'digest',j.digest,
 'file_id',coalesce((SELECT mf.id::text FROM mymedia.edition e JOIN mymedia.media_file mf ON mf.edition_id=e.id WHERE e.media_id=j.item_id),''),
 'root',coalesce(f.root,''),'path',coalesce(f.path,''),
 'duration',coalesce((f.media_info->>'duration')::float8,0))::text data
FROM claimed j LEFT JOIN mymedia.review_file f ON f.id=j.item_id AND f.fingerprint=j.version
 AND CASE WHEN j.review OR j.auto_fill THEN f.media_info->>'captionReview' IS NULL ELSE f.media_info->>'captionReview'='missing' END AND coalesce(f.media_info->>'chinese','')<>'yes'
 AND (coalesce(f.media_info->>'sidecar','no')='no' OR (j.review AND f.media_info->>'sidecar'='unknown') OR j.digest IS NOT NULL)
 AND f.problem=''
