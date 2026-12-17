WITH input AS (SELECT $1::jsonb v), changed AS (
 UPDATE mymedia.harvest h SET status=CASE v->>'action' WHEN 'pause' THEN 'paused' WHEN 'cancel' THEN 'cancelled' WHEN 'resume' THEN coalesce(before_pause,'queued') ELSE 'queued' END,
 before_pause=CASE WHEN v->>'action'='pause' AND status IN ('review','failed') THEN status END,claim=NULL,due=now(),failures=CASE WHEN v->>'action'='retry' THEN 0 ELSE failures END
 FROM input WHERE library=(v->>'library')::uuid
 AND (h.id::text=v->>'id' OR (v->>'id' IS NULL AND h.batch::text=v->>'batch'))
 AND CASE v->>'action' WHEN 'pause' THEN status IN ('queued','running','review','failed') WHEN 'resume' THEN status='paused'
 WHEN 'cancel' THEN status IN ('queued','running','paused','review','failed') WHEN 'retry' THEN (status='failed' OR (status='queued' AND failures>0)) ELSE false END
 RETURNING h.id
) SELECT json_build_object('count',count(*))::text data FROM changed
