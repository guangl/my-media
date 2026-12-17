WITH result AS (SELECT $1::jsonb v)
UPDATE mymedia.harvest SET
 status=CASE WHEN v->>'status'='failed' AND failures<w.retries THEN 'queued' ELSE v->>'status' END,
 failures=failures+(v->>'status'='failed')::int,
 output=CASE WHEN v->>'status'='done' AND jsonb_typeof(request->'export')='object' THEN 'pending' ELSE '' END,
 due=CASE WHEN v->>'status'='failed' THEN now()+make_interval(secs=>w.delay) ELSE now() END,claim=NULL,finished=now(),
 candidates=coalesce(v->'candidates','[]'),note=coalesce(v->>'note',''),record=v->'record'
FROM result,mymedia.work_limit w WHERE w.kind='metadata' AND id=(v->>'id')::uuid AND claim=(v->>'claim')::uuid
