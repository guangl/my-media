WITH gate AS MATERIALIZED (SELECT mymedia.in_window('segment') AND mymedia.work_claim('segment',$1) locked),
 pick AS (
 SELECT s.item_id FROM mymedia.segment_analysis s,gate WHERE gate.locked AND mymedia.dependencies_ready(s.item_id,'segment')
 AND NOT EXISTS (SELECT FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
                 WHERE c.id IN (s.item_id,s.peer_id) AND NOT c.removed AND c.root=ANY(l.unavailable))
 AND ((status='queued' AND (retry_at IS NULL OR retry_at<=now())) OR (status='running' AND updated<now()-interval '1 minute'))
 ORDER BY priority DESC,updated,item_id LIMIT 1 FOR UPDATE OF s SKIP LOCKED
), task AS (
 UPDATE mymedia.segment_analysis s SET status='running',updated=now(),lease=gen_random_uuid()
 FROM pick WHERE s.item_id=pick.item_id RETURNING s.*
)
SELECT json_build_object('lease',t.lease,'files',(
 SELECT json_agg(json_build_object('id',f.id,'number',f.episode,'path',f.path,'root',f.root,'version',f.fingerprint,
  'duration',coalesce((f.media_info->>'duration')::float8,0)) ORDER BY (f.id=t.item_id) DESC)
 FROM mymedia.review_file f
 WHERE (f.id=t.item_id AND f.fingerprint=t.version) OR (f.id=t.peer_id AND f.fingerprint=t.peer_version)
), 'previous', (
 SELECT json_build_object('id',p.id,'number',p.episode,'path',p.path,'root',p.root,'version',p.fingerprint,
  'duration',coalesce((p.media_info->>'duration')::float8,0))
 FROM mymedia.review_file a JOIN mymedia.review_file p USING(library_id,series,year,season)
 WHERE a.id=t.item_id AND a.fingerprint=t.version AND a.episode ~ '^[0-9]{1,9}$'
 AND p.episode ~ '^[0-9]{1,9}$' AND p.id<>t.peer_id
 AND CASE WHEN p.episode ~ '^[0-9]{1,9}$' THEN p.episode::int END
     < CASE WHEN a.episode ~ '^[0-9]{1,9}$' THEN a.episode::int END
 ORDER BY p.episode::int DESC,p.id LIMIT 1
))::text data FROM task t
