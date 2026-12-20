WITH duplicates AS (
 SELECT library_id,sum(n-1) extra FROM (
   SELECT f.library_id,d.digest,count(*) n FROM mymedia.file_digest d
   CROSS JOIN LATERAL (SELECT library_id FROM mymedia.review_file WHERE id=d.item_id AND digest=d.digest LIMIT 1) f
   WHERE d.digest IS NOT NULL GROUP BY f.library_id,d.digest HAVING count(*)>1
 ) d GROUP BY library_id
), work AS (
 SELECT status,updated FROM mymedia.subtitle_job
 UNION ALL SELECT status,updated FROM mymedia.deep_check
 UNION ALL SELECT status,updated FROM mymedia.segment_analysis
 UNION ALL SELECT status,updated FROM mymedia.file_plan WHERE status<>'preview'
), libraries AS (
 SELECT l.id,l.name,l.kind,coalesce(d.extra,0) duplicates,cardinality(l.unavailable) offline
 FROM mymedia.library l LEFT JOIN duplicates d ON d.library_id=l.id WHERE NOT retired
)
SELECT jsonb_build_object('libraries',coalesce((SELECT jsonb_agg(to_jsonb(l) ORDER BY l.name) FROM libraries l),'[]'),
 'upgrades',coalesce((SELECT jsonb_agg(to_jsonb(u) ORDER BY u.id DESC) FROM mymedia.upgrade_log u),'[]'),
 'background',(SELECT jsonb_build_object('waiting',count(*) FILTER(WHERE status='queued'),
     'running',count(*) FILTER(WHERE status='running'),
     'failed',count(*) FILTER(WHERE status IN ('failed','interrupted','stopped') AND updated>now()-interval '24 hours')) FROM work),
 'alerts',coalesce((SELECT jsonb_agg(to_jsonb(a) ORDER BY a.created DESC) FROM
   (SELECT id,created,category,message FROM mymedia.event_log WHERE warning AND created>now()-interval '24 hours' ORDER BY created DESC LIMIT 6) a),'[]'),
 'providers',coalesce((SELECT jsonb_agg(provider ORDER BY provider) FROM mymedia.services),'[]'),
 'databaseBytes',pg_database_size(current_database()),
 'waiting',(SELECT count(*) FROM mymedia.scan WHERE status='queued'),
 'latest',coalesce((SELECT jsonb_agg(to_jsonb(r)) FROM (SELECT coalesce(nullif(fields->>'title',''),series) title,added_at FROM mymedia.catalog WHERE NOT removed ORDER BY added_at DESC,id LIMIT 6) r),'[]'),
 'failedScans',(SELECT count(*) FROM mymedia.scan WHERE status='failed' AND updated>now()-interval '24 hours'))::text AS data
