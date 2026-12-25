WITH recent(kind,item,library,status,updated,detail,control,priority,started,progress,failures,retry_at,file_count) AS (
 (SELECT 'subtitle',item_id,NULL::uuid,status,updated,concat_ws(' · ',nullif(stage,''),nullif(detail,'')),
  control,priority,started,progress,failures,retry_at,NULL::integer
  FROM mymedia.subtitle_job)
 UNION ALL
 (SELECT 'segment',item_id,NULL,status,updated,CASE WHEN status='failed' OR retry_at IS NOT NULL THEN '文件变更、解码失败或分析超时'
  WHEN status='running' THEN progress::int||'/4 段采样' ELSE jsonb_array_length(candidates)||' 个候选片段' END,
  control,priority,started,progress,failures,retry_at,NULL
  FROM mymedia.segment_analysis)
 UNION ALL
 (SELECT 'deep',item_id,NULL,status,updated,CASE WHEN status='failed' OR retry_at IS NOT NULL THEN '文件变更、无法解码或检查超时'
  ELSE jsonb_array_length(findings)||' 项异常' END,control,priority,started,progress,failures,retry_at,NULL
  FROM mymedia.deep_check)
 UNION ALL
 (SELECT 'metadata',item_id,NULL,status,updated,CASE WHEN status='running' THEN '采集资料与缩略图' ELSE note END,
  NULL,priority,started,NULL,failures,retry_at,NULL
  FROM mymedia.metadata_queue)
 UNION ALL
 (SELECT 'file',NULL,library_id,status,updated,
  concat_ws(' · ',manifest->>'action',jsonb_array_length(completed)||'/'||jsonb_array_length(manifest->'files'),nullif(message,'')),
  NULL,NULL,created,jsonb_array_length(completed),NULL,NULL,jsonb_array_length(manifest->'files')
  FROM mymedia.file_plan WHERE status<>'preview')
), grouped AS (
 SELECT *, CASE WHEN status IN ('running','queued','paused','done','cancelled') THEN status
               WHEN status='completed' THEN 'done' ELSE 'attention' END AS bucket
 FROM recent WHERE $1='' OR kind=$1
), ranked AS (
 SELECT *,count(*) OVER w AS available, row_number() OVER w AS pos
 FROM grouped WHERE $2='' OR bucket=$2
 WINDOW w AS (PARTITION BY kind,bucket ORDER BY updated DESC,item,library,control ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING)
), page AS MATERIALIZED (SELECT * FROM ranked WHERE pos>$3 AND pos<=$3+100), rows AS (
 SELECT r.available,r.pos,r.kind,r.updated,r.detail,r.status,coalesce(c.path,l.name) AS source,CASE WHEN r.kind='metadata' THEN (md5(concat_ws(':',c.id,c.revision,c.claim,c.refresh_at,c.refresh_hold,c.refresh_priority)))::uuid ELSE r.control END AS control,r.priority,r.failures,r.retry_at,
 (SELECT seconds FROM mymedia.job_duration WHERE kind=r.kind) AS typical,
 CASE WHEN r.status='running' THEN extract(epoch FROM now()-r.started) END AS elapsed,
 CASE WHEN r.status='running' THEN r.progress END AS progress,
 (r.status='queued' AND r.kind IN ('subtitle','segment','deep') AND NOT mymedia.dependencies_ready(r.item,r.kind)) AS blocked,
 CASE WHEN r.kind='subtitle' AND r.status='running' AND r.progress>0 THEN (c.media_info->>'duration')::float8 END AS review_duration,
 CASE r.kind WHEN 'file' THEN r.file_count WHEN 'deep' THEN (c.media_info->>'duration')::float8 WHEN 'segment' THEN 4 END AS total,
 (r.kind='subtitle' AND r.status='queued' AND r.priority<=0 AND EXISTS(SELECT FROM mymedia.subtitle_job j JOIN mymedia.scan s ON s.library_id=c.library_id WHERE j.item_id=r.item AND j.review AND s.status='running' AND s.expires>now())) AS scanning
 FROM page r LEFT JOIN LATERAL (SELECT * FROM mymedia.catalog WHERE id=r.item LIMIT 1) c ON true LEFT JOIN mymedia.library l ON l.id=r.library
)
SELECT json_build_object(
 'playing',$4::boolean,
 'cooldownLeft',(SELECT greatest(0,ceil(extract(epoch FROM (
  CASE w.kind
    WHEN 'metadata' THEN greatest((SELECT max(refreshed_at) FROM mymedia.catalog),(SELECT max(finished) FROM mymedia.harvest))
    WHEN 'file' THEN (SELECT max(updated) FROM mymedia.file_plan WHERE status NOT IN ('running','preview'))
    ELSE (SELECT max(updated) FROM grouped WHERE status IN ('done','failed'))
  END + make_interval(secs=>w.cooldown)-now()))))
 FROM mymedia.work_limit w WHERE w.kind=$1 AND w.cooldown>0),
 'speed',(SELECT count(*) FROM grouped WHERE bucket='done' AND updated>now()-interval '5 minutes')/5.0,
 'pending',(SELECT count(*) FROM grouped WHERE bucket IN ('queued','running')),
 'windows',(SELECT json_agg(json_build_object('kind',kind,'cron',cron,'minutes',minutes,'due',due,'open',mymedia.in_window(kind))) FROM mymedia.work_limit WHERE kind<>'deep'),
 'limits',(SELECT json_agg(CASE WHEN kind='file' THEN (to_jsonb(w)-ARRAY['cron','minutes','due','opened_until'])-'idle'-'retries'-'delay' ELSE (to_jsonb(w)-ARRAY['cron','minutes','due','opened_until']) END ORDER BY kind) FROM mymedia.work_limit w),
 'recent',coalesce((SELECT json_agg(r ORDER BY updated DESC,pos) FROM rows r),'[]')
)::text AS data
