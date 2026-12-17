WITH input AS (SELECT $1::jsonb v), submitted AS (
 INSERT INTO mymedia.harvest(library,batch,request)
 SELECT l.id,b.id,CASE WHEN r->>'external'='' AND r->>'kind'<>'av' AND r->>'provider' IS NULL
 THEN r||coalesce((SELECT jsonb_build_object('provider',h.request->>'provider','external',h.request->>'external')
 FROM mymedia.harvest h WHERE library=l.id AND h.status='done' AND h.request->>'confirmed'='true'
 AND h.request->>'query'=r->>'query' AND h.request->>'kind'=r->>'kind' AND h.request->'year'=r->'year'
 AND h.request->'source_files'=r->'source_files'
 AND jsonb_path_query_array(h.request,'$.targets[*].id')=jsonb_path_query_array(r,'$.targets[*].id')
 ORDER BY h.created DESC LIMIT 1),'{}') ELSE r END FROM input
 CROSS JOIN (SELECT gen_random_uuid() id) b
 CROSS JOIN LATERAL jsonb_array_elements(v->'items') r
 CROSS JOIN mymedia.library l WHERE l.id=(v->>'library')::uuid AND NOT l.retired
 AND NOT EXISTS (
   SELECT FROM jsonb_array_elements(r->'targets') t
   WHERE NOT EXISTS(SELECT FROM mymedia.catalog c WHERE c.id=(t->>'id')::uuid
    AND c.library_id=l.id AND c.revision=(t->>'revision')::bigint AND NOT c.removed))
 RETURNING batch
)
SELECT json_build_object('batch',batch,'count',count(*))::text data FROM submitted GROUP BY batch
