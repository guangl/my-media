WITH gate AS MATERIALIZED (SELECT mymedia.in_window('metadata') AND mymedia.work_claim('metadata',$1) locked), due AS (
 SELECT h.id FROM mymedia.harvest h,gate WHERE gate.locked AND h.due<=now() AND (status IN ('queued','running') OR output='pending')
 ORDER BY h.due,h.created,h.id LIMIT 1 FOR UPDATE OF h SKIP LOCKED
)
UPDATE mymedia.harvest h SET status=CASE WHEN h.status='done' THEN 'done' ELSE 'running' END,claim=gen_random_uuid(),due=now()+interval '2 minutes'
FROM due WHERE h.id=due.id
RETURNING json_build_object('id',h.id,'claim',h.claim,'request',request,'library',h.library,'output',h.output)::text data
