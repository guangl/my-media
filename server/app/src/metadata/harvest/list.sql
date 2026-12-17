WITH input AS (SELECT $1::jsonb v), page AS (
 SELECT h.id,h.batch,h.status,h.output,h.created,h.note,h.failures,h.finished,h.applied,h.request,h.candidates,
 h.record->'fields'->>'title' title,h.record->'fields'->'original_languages' languages,
 h.record->'fields'->>'cover_url' cover, count(*) over() total
 FROM mymedia.harvest h,input WHERE library=(v->>'library')::uuid
 AND (coalesce(v->>'batch','')='' OR h.batch::text=v->>'batch')
 AND (coalesce(v->>'status','')='' OR h.status=v->>'status')
 AND (coalesce(v->>'kind','')='' OR request->>'kind'=v->>'kind')
 AND (coalesce(v->>'language','')='' OR (h.record->'fields'->'original_languages') ? (v->>'language'))
 AND (coalesce(v->>'q','')='' OR position(lower(v->>'q') in lower(concat_ws(' ',request->>'query',record->'fields'->>'title',record->>'work_id')))>0)
 ORDER BY h.created DESC,h.id LIMIT 30 OFFSET coalesce(($1::jsonb->>'offset')::integer,0)
)
SELECT coalesce(json_agg(page),'[]')::text data FROM page
