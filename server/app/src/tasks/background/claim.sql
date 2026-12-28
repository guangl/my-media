WITH gate AS MATERIALIZED (SELECT mymedia.in_window('segment') AND mymedia.work_claim('segment',$1) locked),
 pick AS (
 SELECT s.item_id FROM mymedia.segment_analysis s,gate WHERE gate.locked AND mymedia.dependencies_ready(s.item_id,'segment')
 AND NOT EXISTS (SELECT FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
                 WHERE c.id IN (s.item_id,s.peer_id) AND NOT c.removed AND c.root=ANY(l.unavailable))
 AND ((status='queued' AND (retry_at IS NULL OR retry_at<=now())) OR (status='running' AND updated<now()-interval '1 minute'))
 ORDER BY priority DESC,updated,item_id LIMIT 1 FOR UPDATE OF s SKIP LOCKED
), task AS (
 UPDATE mymedia.segment_analysis s SET status='running',updated=now(),lease=gen_random_uuid()
 FROM pick WHERE s.item_id=pick.item_id RETURNING s.*
)
, previous AS (
 SELECT p.id
 FROM task t JOIN mymedia.review_file a ON a.id=t.item_id AND a.fingerprint=t.version
 JOIN mymedia.review_file p USING(library_id,series,year,season)
 WHERE a.episode ~ '^[0-9]{1,9}$' AND p.episode ~ '^[0-9]{1,9}$' AND p.id<>t.peer_id
 AND CASE WHEN p.episode ~ '^[0-9]{1,9}$' THEN p.episode::int END
     < CASE WHEN a.episode ~ '^[0-9]{1,9}$' THEN a.episode::int END
 ORDER BY p.episode::int DESC,p.id LIMIT 1
)
SELECT t.lease,f.id,f.episode AS number,f.path,f.root,f.fingerprint AS version,
       coalesce(f.probe_duration,0) AS duration,f.id=(SELECT id FROM previous) AS previous
FROM task t LEFT JOIN mymedia.review_file f
 ON (f.id=t.item_id AND f.fingerprint=t.version) OR (f.id=t.peer_id AND f.fingerprint=t.peer_version)
    OR f.id=(SELECT id FROM previous)
ORDER BY (f.id=t.item_id) DESC,f.id
