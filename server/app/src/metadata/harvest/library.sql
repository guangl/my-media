WITH selection(id,revision,position) AS (
 VALUES ($8::uuid, $9::text, $10::integer)
), entries AS (
 SELECT c.id,c.revision,c.series,c.year,c.season,c.provider,c.external_id,c.path,
   c.meta_title title,s.position,l.kind AS library_kind
 FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN selection s ON s.id=c.id AND s.revision=c.revision::text

 WHERE (NOT $3::boolean OR s.id IS NOT NULL)
 AND library_id=$1::uuid AND l.kind=ANY($2::text[])
 AND NOT l.retired AND NOT removed AND missing_since IS NULL AND problem='' AND NOT (root=ANY(l.unavailable))
 AND (NOT $4::boolean OR coalesce(meta_summary,'')='')
 AND (NOT $5::boolean OR coalesce(meta_poster,'')='')
 AND (NOT $6::boolean OR (episode<>'' AND coalesce(meta_episode_summary,'')=''))
 AND (NOT $7::boolean OR external_id='')
 ORDER BY s.position,c.id LIMIT 30001
)
SELECT id,revision::text,series,year,library_kind,provider,external_id,season,
 regexp_replace(path,'^.*/','') filename,title,position FROM entries ORDER BY position,id
