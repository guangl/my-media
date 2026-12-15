WITH gate AS MATERIALIZED (SELECT pg_try_advisory_xact_lock(484917306) locked),
pick AS (
 SELECT item_id FROM mymedia.subtitle_job,gate WHERE gate.locked AND (SELECT mymedia.work_ready('subtitle'))
 AND (status='queued' OR (status='running' AND updated<now()-interval '1 minute'))
 AND NOT EXISTS (SELECT FROM mymedia.subtitle_job WHERE status='running' AND updated>=now()-interval '1 minute')
 ORDER BY updated,item_id LIMIT 1 FOR UPDATE OF subtitle_job SKIP LOCKED
), claimed AS (
 UPDATE mymedia.subtitle_job j SET status='running',lease=gen_random_uuid(),attempt=attempt+1,
 updated=now(),stage='核对版本',detail='' FROM pick WHERE pick.item_id=j.item_id RETURNING j.*
)
SELECT json_build_object('review',j.review,'lease',j.lease,'version',j.version,'digest',j.digest,
 'root',coalesce(f.root,''),'path',coalesce(f.path,''),
 'duration',coalesce((f.media_info->>'duration')::float8,0))::text data
FROM claimed j LEFT JOIN mymedia.review_file f ON f.id=j.item_id AND f.fingerprint=j.version
 AND CASE WHEN j.review THEN f.media_info->>'captionReview' IS NULL ELSE f.media_info->>'captionReview'='missing' END AND coalesce(f.media_info->>'chinese','')<>'yes'
 AND (coalesce(f.media_info->>'sidecar','no')='no' OR (j.review AND f.media_info->>'sidecar'='unknown') OR j.digest IS NOT NULL)
 AND f.problem=''
