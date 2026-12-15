WITH gate AS MATERIALIZED(SELECT pg_try_advisory_xact_lock(484917305) locked), pick AS (
 SELECT s.item_id FROM mymedia.segment_analysis s,gate WHERE gate.locked AND (SELECT mymedia.work_ready('segment'))
 AND (s.status='queued' OR (s.status='running' AND s.updated<now()-interval '1 minute'))
 AND NOT EXISTS(SELECT FROM mymedia.deep_check WHERE status='running' AND updated>=now()-interval '1 minute')
 AND NOT EXISTS(SELECT FROM mymedia.segment_analysis WHERE status='running' AND updated>=now()-interval '1 minute')
 ORDER BY s.updated,s.item_id LIMIT 1 FOR UPDATE OF s SKIP LOCKED
), task AS (
 UPDATE mymedia.segment_analysis s SET status='running',updated=now(),lease=gen_random_uuid()
 FROM pick WHERE s.item_id=pick.item_id RETURNING s.*
)
SELECT json_build_object('lease',t.lease,'files',(
 SELECT json_agg(json_build_object('path',f.path,'root',f.root,'version',f.fingerprint,
  'duration',coalesce((f.media_info->>'duration')::float8,0)) ORDER BY (f.id=t.item_id) DESC)
 FROM mymedia.review_file f
 WHERE (f.id=t.item_id AND f.fingerprint=t.version) OR (f.id=t.peer_id AND f.fingerprint=t.peer_version)
))::text data FROM task t
