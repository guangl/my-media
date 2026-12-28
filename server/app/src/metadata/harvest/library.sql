-- The legacy library action always lists files. Only previewLibrary accepts a selection.
WITH options AS (
 SELECT CASE WHEN $1::jsonb->>'action'='previewLibrary' THEN $1::jsonb ELSE $1::jsonb-'targets' END AS v
), selection AS (
 SELECT (t->>'id')::uuid id,t->>'revision' revision,position
 FROM options, jsonb_array_elements(v->'targets') WITH ORDINALITY AS selected(t,position)
), entries AS (
 SELECT c.id,c.revision,c.series,c.year,c.season,c.provider,c.external_id,c.path,
   c.fields->>'title' title,s.position,CASE WHEN l.kind='movie' OR (l.kind='documentary' AND c.season='') THEN 'movie' ELSE 'series' END AS media_kind
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN selection s ON s.id=c.id AND s.revision=c.revision::text
 CROSS JOIN options
 WHERE (NOT (v ? 'targets') OR s.id IS NOT NULL)
 AND library_id=(v->>'library')::uuid AND l.kind IN ('series','anime','documentary','movie')
 AND NOT l.retired AND NOT removed AND missing_since IS NULL AND problem='' AND NOT (root=ANY(l.unavailable))
 AND CASE v->>'missing' WHEN 'summary' THEN coalesce(fields->>'summary','')=''
 WHEN 'poster' THEN coalesce(fields->>'poster','')=''
 WHEN 'episode' THEN episode<>'' AND coalesce(fields->>'episodeSummary','')=''
 WHEN 'unmatched' THEN external_id='' ELSE true END
 ORDER BY s.position,c.id LIMIT 30001
), files AS (
 SELECT id,revision,series,year,season,media_kind,provider,external_id,position,
   regexp_replace(path,'^.*/','') filename,title
 FROM entries
), candidates AS (
 SELECT *,CASE WHEN v->>'kind'='av' OR provider='av' THEN 'av' ELSE media_kind END kind,
   CASE WHEN v->>'kind'='av' OR provider='av' THEN coalesce(nullif(external_id,''),nullif(regexp_replace(filename,'[.][^.]+$',''),''),title)
     ELSE coalesce(nullif(series,''),CASE WHEN position IS NOT NULL THEN nullif(title,'') END,filename) END query,
   CASE WHEN year ~ '^[0-9]{4}$' THEN year::integer END release_year,
   CASE WHEN v->>'kind'<>'av' AND provider NOT IN ('local','av') THEN external_id ELSE '' END external
 FROM files CROSS JOIN options
), works AS (
 SELECT query,kind,release_year,external,season,
   CASE WHEN external<>'' THEN provider END source,
   min(position) first_position,min(id::text) first_id,
   json_agg(json_build_object('id',id,'revision',revision::text) ORDER BY position,id) targets,
   json_agg(filename ORDER BY position,id) source_files
 FROM candidates
 GROUP BY query,kind,release_year,external,season,CASE WHEN external<>'' THEN provider END
)
SELECT CASE WHEN v->>'action'='previewLibrary' THEN
  json_build_object('count',(SELECT count(*) FROM files),'works',coalesce((
    SELECT json_agg(json_strip_nulls(json_build_object('query',query,'kind',kind,'provider',source,
      'year',release_year,'external',external,'targets',targets,'source_files',source_files))
      ORDER BY first_position,first_id) FROM works),'[]'))
ELSE (SELECT coalesce(json_agg(json_build_object('id',id,'revision',revision::text,'series',series,'year',year,'kind',media_kind,
 'provider',provider,'externalId',external_id,'season',season,'path',filename) ORDER BY id),'[]') FROM files)
END::text data FROM options
