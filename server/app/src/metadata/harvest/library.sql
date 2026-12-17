WITH options AS (SELECT $1::jsonb v), entries AS (
 SELECT c.*,CASE WHEN l.kind='movie' OR (l.kind='documentary' AND c.season='') THEN 'movie' ELSE 'series' END AS media_kind
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id, options
 WHERE library_id=(v->>'library')::uuid AND l.kind IN ('series','anime','documentary','movie')
 AND NOT l.retired AND NOT removed AND missing_since IS NULL AND problem='' AND NOT (root=ANY(l.unavailable))
 AND CASE v->>'missing' WHEN 'summary' THEN coalesce(fields->>'summary','')=''
 WHEN 'poster' THEN coalesce(fields->>'poster','')=''
 WHEN 'episode' THEN episode<>'' AND coalesce(fields->>'episodeSummary','')=''
 WHEN 'unmatched' THEN external_id='' ELSE true END
 ORDER BY c.id LIMIT 30001
)
SELECT coalesce(json_agg(json_build_object('id',id,'revision',revision::text,'series',series,'year',year,'kind',media_kind,
 'provider',provider,'externalId',external_id,'season',season,'path',regexp_replace(path,'^.*/',''))),'[]')::text data FROM entries
