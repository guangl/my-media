WITH input AS (SELECT $1::jsonb v), chosen AS (
 SELECT h.*,jsonb_build_object('confirmed',true,'provider',v->>'provider','external',v->>'external') patch
 FROM mymedia.harvest h,input WHERE library=(v->>'library')::uuid AND request->>'kind'<>'av'
 AND (id::text=v->>'id' OR (v->'ids') ? id::text) AND status IN ('review','failed','done') FOR UPDATE OF h
), revised AS (
 UPDATE mymedia.harvest h SET request=c.request||c.patch,status='queued',candidates='[]',note='',due=now(),failures=0
 FROM chosen c WHERE h.id=c.id AND c.status<>'done' RETURNING h.id
), rerun AS (
 INSERT INTO mymedia.harvest(batch,library,request)
 SELECT batch,library,request||patch FROM chosen WHERE status='done' RETURNING id
)
SELECT json_build_object('count',(SELECT count(*) FROM revised)+(SELECT count(*) FROM rerun))::text data
