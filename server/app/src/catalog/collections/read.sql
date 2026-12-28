WITH lib AS (
 SELECT l.id,l.language,coalesce(s.revision,0) revision,coalesce(s.collapsed,true) collapsed,
    coalesce(s.edits,'{}') edits
 FROM mymedia.library l LEFT JOIN mymedia.collection_settings s ON s.library_id=l.id
 WHERE l.id=$1::uuid AND NOT retired AND l.kind='movie'
), films AS MATERIALIZED (
 SELECT c.id,c.path,CASE WHEN c.provider='av' THEN nullif(btrim(c.fields->>'movieSeries'),'') END movie_series,
   CASE WHEN c.fields#>>'{_machine,movieSeries}'=c.fields->>'movieSeries'
        THEN nullif(btrim(c.fields#>>'{_machineSource,movieSeries}'),'') END original_series,
   coalesce(nullif(c.fields->>'title',''),c.series) title,
   c.fields->>'date' released,c.fields->>'poster' poster,
   c.problem='' AND NOT c.held AND c.missing_since IS NULL playable,
   CASE WHEN c.provider='tmdb' AND c.external_id<>'' THEN 'tmdb:'||c.external_id ELSE 'file:'||c.id::text END part,
   CASE WHEN c.provider='tmdb' AND c.external_id=c.fields->>'_setMovie' THEN c.fields->>'_setId' END source
 FROM mymedia.catalog c JOIN lib ON c.library_id=lib.id WHERE NOT c.removed
), series_names AS (
 SELECT f.*,lower(regexp_replace(normalize(coalesce(original_series,movie_series),NFKC),
                                 '[[:space:]]+', '', 'g')) normalized
 FROM films f WHERE movie_series IS NOT NULL
), series_parts AS (
 -- Providers supply both English and Japanese originals for this series.
 SELECT n.*, 'av:series:'||md5(CASE normalized WHEN 'newfaceno.1style' THEN '新人no.1style'
                                               ELSE normalized END) group_id,
        'av:'||md5(movie_series) old_id
 FROM series_names n WHERE normalized<>''
), legacy AS (
 -- A translated name shared by several originals cannot identify a single edit target.
 SELECT old_id,min(group_id) group_id
 FROM series_parts CROSS JOIN lib WHERE lib.edits ? old_id
 GROUP BY old_id HAVING count(DISTINCT group_id)=1
), sources AS (
 SELECT 'tmdb:'||s.external_id id,s.title,s.summary,s.poster,s.backdrop,s.parts
 FROM mymedia.collection_source s JOIN lib ON s.language=lib.language
 WHERE EXISTS(SELECT FROM films f WHERE f.source=s.external_id)
 UNION ALL
 SELECT group_id,mode() WITHIN GROUP (ORDER BY movie_series),'',min(poster),'',
   jsonb_agg(jsonb_build_object('key',part,'title',title,'date',released,'poster',poster))
 FROM series_parts GROUP BY group_id
), groups AS (
 SELECT s.id,s.title,s.summary,s.poster,s.backdrop,s.parts,coalesce(lib.edits->s.id,lib.edits->previous.edit_id,'{}') edit,
   previous.edit_id
 FROM lib CROSS JOIN sources s
 -- Leave conflicting edits intact rather than arbitrarily choosing one.
 LEFT JOIN (SELECT group_id,min(old_id) edit_id FROM legacy GROUP BY group_id HAVING count(*)=1) previous
 ON previous.group_id=s.id
 UNION ALL
 SELECT e.key,e.value->>'title','','','','[]',e.value,NULL FROM lib CROSS JOIN LATERAL jsonb_each(lib.edits) e
 WHERE e.key LIKE 'manual:%'
), members AS (
 SELECT g.id,g.edit,p->>'key' part,p->>'title' title,p->>'date' released,p->>'poster' poster
 FROM groups g CROSS JOIN LATERAL jsonb_array_elements(g.parts) p
 WHERE NOT coalesce(g.edit->'excluded','[]') ? (p->>'key')
 UNION ALL
 SELECT g.id,g.edit,added.key,NULL,NULL,NULL FROM groups g
 CROSS JOIN LATERAL jsonb_array_elements_text(g.edit->'added') added(key)
 WHERE NOT EXISTS (SELECT FROM jsonb_array_elements(g.parts) p WHERE p->>'key'=added.key)
), copies AS (
 SELECT part,min(title) title,min(released) released,min(poster) poster,
   jsonb_agg(jsonb_build_object('id',id,'path',path,'playable',playable) ORDER BY playable DESC,path) versions
 FROM films WHERE part IN (SELECT part FROM members) GROUP BY part
), resolved AS (
 SELECT m.id,m.part,coalesce(c.title,m.title,'') title,
    coalesce(nullif(m.released,''),c.released,'') released,coalesce(nullif(c.poster,''),m.poster,'') poster,
    coalesce(c.versions,'[]') versions,
    array_position(ARRAY(SELECT jsonb_array_elements_text(m.edit->'order')),m.part) pos
 FROM members m LEFT JOIN copies c USING(part)
 WHERE c.part IS NOT NULL OR m.title IS NOT NULL
), ordered AS (
 SELECT id, jsonb_agg(jsonb_build_object('key',part,'title',title,'date',released,'poster',poster,'versions',versions,
   'future',released>to_char(current_date,'YYYY-MM-DD'))
   ORDER BY pos NULLS LAST,nullif(released,'') NULLS LAST,part) items
 FROM resolved GROUP BY id
)
SELECT jsonb_build_object('revision',lib.revision,'collapsed',lib.collapsed,'groups',coalesce((
 SELECT jsonb_agg(jsonb_build_object('id',g.id,'legacy',g.edit_id,'title',coalesce(g.edit->>'title',g.title),'summary',g.summary,
   'poster',g.poster,'backdrop',g.backdrop,'custom',g.edit ? 'order','hidden',coalesce((g.edit->>'hidden')::boolean,false),
   'items',coalesce(o.items,'[]')) ORDER BY g.title,g.id)
 FROM groups g LEFT JOIN ordered o USING(id)),'[]'))::text data FROM lib
