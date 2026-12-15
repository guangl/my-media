WITH recent(kind, item, library, status, updated, detail) AS (
 (SELECT 'subtitle',item_id,NULL::uuid,status,updated,concat_ws(' · ',nullif(stage,''),nullif(detail,''))
  FROM mymedia.subtitle_job ORDER BY updated DESC LIMIT 30)
 UNION ALL
 (SELECT 'segment',item_id,NULL,status,updated,jsonb_array_length(candidates)||' 个候选片段'
  FROM mymedia.segment_analysis ORDER BY updated DESC LIMIT 30)
 UNION ALL
 (SELECT 'deep',item_id,NULL,status,updated,jsonb_array_length(findings)||' 项异常'
  FROM mymedia.deep_check ORDER BY updated DESC LIMIT 30)
 UNION ALL
 (SELECT 'file',NULL,library_id,status,updated,
  concat_ws(' · ',manifest->>'action',jsonb_array_length(completed)||'/'||jsonb_array_length(manifest->'files'),nullif(message,''))
  FROM mymedia.file_plan WHERE status<>'preview' ORDER BY updated DESC LIMIT 30)
), rows AS (
 SELECT r.kind,r.updated,r.detail,r.status,coalesce(c.path,l.name) AS source FROM recent r
 LEFT JOIN mymedia.catalog c ON c.id=r.item LEFT JOIN mymedia.library l ON l.id=r.library
)
SELECT json_build_object(
 'limits',(SELECT json_agg(w ORDER BY kind) FROM mymedia.work_limit w),
 'recent',coalesce((SELECT json_agg(r ORDER BY updated DESC) FROM rows r),'[]')
)::text AS data
