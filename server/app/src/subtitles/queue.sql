WITH selected AS (
 SELECT DISTINCT * FROM jsonb_to_recordset($2::jsonb) q(id uuid, revision bigint)
), eligible AS (
 SELECT f.id,f.fingerprint FROM mymedia.review_file f
 LEFT JOIN selected ON selected.id=f.id AND selected.revision=f.revision
 WHERE f.library_id=$1::uuid AND f.problem=''
 AND ($5='' OR EXISTS(SELECT FROM mymedia.catalog_card x WHERE x.id=f.id AND x.identity=$5 AND ($6='' OR x.season=$6))) AND ($3 OR selected.id IS NOT NULL)
 AND CASE WHEN $4 THEN f.media_info->>'captionReview' IS NULL ELSE f.media_info->>'captionReview'='missing' END
 AND coalesce(f.media_info->>'chinese','')<>'yes'
 AND coalesce(f.media_info->>'sidecar','no')<>'yes'
 AND ($4 OR coalesce(f.media_info->>'sidecar','no')='no')
)
INSERT INTO mymedia.subtitle_job(item_id,version,status,review)
SELECT id,fingerprint,'queued',$4 FROM eligible ORDER BY id
ON CONFLICT(item_id) DO UPDATE SET status='queued',auto_fill=false,version=excluded.version,review=excluded.review,
 updated=now(),lease=NULL,stage='',detail='',digest=NULL
WHERE mymedia.subtitle_job.status NOT IN ('queued','running','paused')
 OR mymedia.subtitle_job.version<>excluded.version
