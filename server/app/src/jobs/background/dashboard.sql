WITH recent(kind,item,library,status,updated,detail,control,priority,started,progress,failures,retry_at) AS (
 (SELECT 'subtitle',item_id,NULL::uuid,status,updated,concat_ws(' · ',nullif(stage,''),nullif(detail,'')),
  control,priority,started,progress,failures,retry_at
  FROM mymedia.subtitle_job ORDER BY updated DESC LIMIT 100)
 UNION ALL
 (SELECT 'segment',item_id,NULL,status,updated,CASE WHEN status='failed' OR retry_at IS NOT NULL THEN '文件变更、解码失败或分析超时'
  WHEN status='running' THEN progress::int||'/4 段采样' ELSE jsonb_array_length(candidates)||' 个候选片段' END,
  control,priority,started,progress,failures,retry_at
  FROM mymedia.segment_analysis ORDER BY updated DESC LIMIT 100)
 UNION ALL
 (SELECT 'deep',item_id,NULL,status,updated,CASE WHEN status='failed' OR retry_at IS NOT NULL THEN '文件变更、无法解码或检查超时'
  ELSE jsonb_array_length(findings)||' 项异常' END,control,priority,started,progress,failures,retry_at
  FROM mymedia.deep_check ORDER BY updated DESC LIMIT 100)
 UNION ALL
 (SELECT 'metadata',item_id,NULL,status,updated,CASE WHEN status='running' THEN '采集资料与缩略图' ELSE note END,
  control,priority,started,NULL,failures,retry_at
  FROM mymedia.metadata_queue ORDER BY updated DESC LIMIT 100)
 UNION ALL
 (SELECT 'file',NULL,library_id,status,updated,
  concat_ws(' · ',manifest->>'action',jsonb_array_length(completed)||'/'||jsonb_array_length(manifest->'files'),nullif(message,'')),
  NULL,NULL,NULL,NULL,NULL,NULL
  FROM mymedia.file_plan WHERE status<>'preview' ORDER BY updated DESC LIMIT 100)
), rows AS (
 SELECT r.kind,r.updated,r.detail,r.status,coalesce(c.path,l.name) AS source,r.control,r.priority,r.failures,r.retry_at,
 CASE WHEN r.status='running' THEN extract(epoch FROM now()-r.started) END AS elapsed,
 CASE WHEN r.status='running' THEN r.progress END AS progress,
 CASE r.kind WHEN 'deep' THEN (c.media_info->>'duration')::float8 WHEN 'segment' THEN 4 END AS total
 FROM recent r LEFT JOIN mymedia.catalog c ON c.id=r.item LEFT JOIN mymedia.library l ON l.id=r.library
)
SELECT json_build_object(
 'limits',(SELECT json_agg(CASE WHEN kind='file' THEN to_jsonb(w)-'idle'-'retries'-'delay' ELSE to_jsonb(w) END ORDER BY kind) FROM mymedia.work_limit w),
 'recent',coalesce((SELECT json_agg(r ORDER BY updated DESC) FROM rows r),'[]')
)::text AS data
