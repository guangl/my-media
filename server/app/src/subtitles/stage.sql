-- Revalidate before each batch, including a retry after a bridge refusal.
-- A revoked lease or a manual pause always belongs to the new owner.
WITH checked AS (
 SELECT j.item_id,l.language,
   j.timing_source IS NOT NULL AND (j.language<>l.language OR j.version<>c.fingerprint
     OR NOT j.auto_fill OR j.review OR c.media_info->>'subtitleTarget' IS DISTINCT FROM l.language)
     AS reset_source,
   CASE
    WHEN j.version<>$4 OR j.language<>$5 OR j.auto_fill<>$8 OR j.review<>$9
         OR j.timing_source IS DISTINCT FROM $14 THEN 'queued'
    WHEN NOT c.removed AND (c.root=ANY(l.unavailable) OR c.note='等待入库整理') THEN 'queued'
    WHEN f.id IS NULL OR f.problem<>'' OR f.fingerprint<>j.version
         OR f.path<>$6 OR f.root<>$7 OR NOT $12 THEN 'cancelled'
    WHEN (l.provider='av' OR c.provider='av' OR f.root LIKE '%/.private-video')<>$10
         OR (j.auto_fill AND NOT $11) THEN 'paused'
    WHEN j.auto_fill AND j.language<>l.language THEN 'queued'
    WHEN $15::text IS NOT NULL AND $15<>mymedia.subtitle_identity(l,c) THEN 'queued'
    WHEN j.timing_source IS NOT NULL THEN
        CASE WHEN mymedia.subtitle_timing(j.timing_source,j.auto_fill,j.review,
                    l.provider='av' OR c.provider='av' OR f.root LIKE '%/.private-video',f.media_info,l.language)
                  THEN 'running'
             WHEN mymedia.subtitle_needed(f.media_info,l.language,j.auto_fill,j.review)
                  THEN 'queued'
             ELSE 'cancelled' END
    WHEN j.auto_fill AND f.media_info->>'subtitleTarget'=l.language THEN 'done'
    WHEN j.language<>l.language
         OR mymedia.subtitle_needed(f.media_info,l.language,j.auto_fill,j.review) IS NOT TRUE
         THEN CASE WHEN j.auto_fill OR j.review THEN 'cancelled' ELSE 'failed' END
    ELSE 'running'
   END AS state
 FROM mymedia.subtitle_job j JOIN mymedia.catalog c ON c.id=j.item_id
 JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.review_file f ON f.id=c.id
 WHERE j.item_id=$13::uuid AND j.status='running' AND j.lease=$1::uuid
 FOR UPDATE OF j
)
UPDATE mymedia.subtitle_job j SET updated=now(),status=checked.state,
 timing_source=CASE WHEN NOT checked.reset_source THEN j.timing_source END,
 digest=CASE WHEN NOT checked.reset_source THEN j.digest END,
 review=CASE WHEN checked.reset_source AND checked.state='queued' AND j.auto_fill
             THEN mymedia.subtitle_chinese(checked.language) ELSE j.review END,
 lease=CASE WHEN checked.state='running' THEN j.lease END,
 stage=CASE WHEN checked.state='running' THEN $2 ELSE '' END,
 progress=CASE WHEN checked.state='running' THEN $3 ELSE 0 END,
 detail=CASE checked.state
    WHEN 'running' THEN j.detail
    WHEN 'queued' THEN '媒体库或任务已变化，等待重新核对'
    WHEN 'done' THEN '已有目标字幕'
    WHEN 'paused' THEN '自动字幕设置或媒体库权限已变化，请检查后继续'
    WHEN 'failed' THEN '影片、目标语言或外挂已变化，不会覆盖已有文件'
    ELSE '影片或字幕状态已变化，取消字幕任务' END
FROM checked WHERE checked.item_id=j.item_id
RETURNING j.status AS data
