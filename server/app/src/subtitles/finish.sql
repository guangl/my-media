-- A scan skips running jobs. Pick up a new language or a disappearing SRT
-- even if the scan finished between the last batch and this completion.
WITH owned AS (
 SELECT j.item_id,l.language,
   j.auto_fill AND (j.language<>l.language OR (j.timing_source IS NOT NULL
     AND c.media_info->>'subtitleTarget' IS DISTINCT FROM l.language)) AS restart,
   c.fingerprint<>j.version AS replaced
 FROM mymedia.subtitle_job j JOIN mymedia.catalog c ON c.id=j.item_id
 JOIN mymedia.library l ON l.id=c.library_id
 WHERE j.item_id=$6::uuid AND j.lease=$1::uuid AND j.status='running' FOR UPDATE OF j
), finished AS (
 UPDATE mymedia.subtitle_job j SET
    status=CASE WHEN owned.restart THEN 'queued' ELSE $2 END,
    detail=CASE WHEN owned.restart THEN '字幕或媒体库语言已变化，等待重新核对' ELSE $3 END,
    updated=now(),lease=NULL,
    timing_source=CASE WHEN NOT owned.restart AND NOT owned.replaced THEN j.timing_source END,
    digest=CASE WHEN NOT owned.restart AND NOT owned.replaced THEN j.digest END,
    review=CASE WHEN owned.restart THEN mymedia.subtitle_chinese(owned.language) ELSE j.review END,
    stage=CASE WHEN owned.restart OR (j.review AND $2='done') THEN '' ELSE j.stage END,
    review_version=CASE WHEN j.review AND $2 IN ('done','failed') THEN 2 ELSE j.review_version END
 FROM owned WHERE j.item_id=owned.item_id
 RETURNING j.item_id,j.version,j.review,j.language
)
UPDATE mymedia.catalog c SET revision=c.revision+1,
 media_info=c.media_info||jsonb_build_object('captionReview','autoHard')
FROM finished j,mymedia.library l WHERE $4 AND j.review AND c.id=j.item_id AND c.fingerprint=j.version
 AND l.id=c.library_id AND j.language=l.language AND mymedia.subtitle_chinese(l.language)
 AND c.path=$5 AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
 AND mymedia.subtitle_needed(c.media_info,l.language,false,true)
