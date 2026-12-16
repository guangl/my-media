-- Title matching offers candidates for review. It never modifies library associations.
WITH anchor AS (
 SELECT id,series,library_id,provider,external_id,mymedia.subject_id(provider,external_id,fields) subject,
  lower(trim(regexp_replace(coalesce(nullif(series,''),fields->>'title'),
    '^(剧场版|劇場版)[[:space:]]*|[[:space:]:：·-]*(前传|前傳|续作|續作|外传|外傳|剧场版|劇場版|特别篇|第[一二三四五六七八九十0-9]+季|OVA|OAD|总集篇).*$', '', 'gi'))) stem
 FROM mymedia.catalog WHERE id=$1::uuid AND NOT removed
), candidates AS (
 SELECT c.id,c.path,c.season,c.episode,c.year,c.series,c.library_id,
 coalesce(nullif(c.fields->>'title',''),nullif(c.series,''),c.path) title,
 coalesce(nullif(c.fields->>'episodeAirDate',''),nullif(c.fields->>'date',''),nullif(c.year,'')) air,
 coalesce(c.fields->>'episodeTitle','') label,l.kind,link.relation linked_relation,
 (c.id=a.id OR (c.library_id=a.library_id AND a.series<>'' AND c.series=a.series)) AS primary_work,
 row_number() OVER (PARTITION BY c.library_id,c.series,c.year,c.season,c.episode,
   CASE WHEN c.episode='' THEN mymedia.cut_key(c.library_id,c.path,c.manual_cut) ELSE '' END
   ORDER BY (c.id=a.id) DESC,c.path,c.id) AS choice
 FROM anchor a CROSS JOIN mymedia.catalog c JOIN mymedia.library l ON c.library_id=l.id
 LEFT JOIN mymedia.anime_links link ON link.subject=a.subject AND link.id=mymedia.subject_id(c.provider,c.external_id,c.fields)
 WHERE NOT c.removed AND NOT l.retired AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
 AND NOT c.root=ANY(l.unavailable) AND l.kind IN ('movie','series','anime','documentary')
 AND (c.id=a.id OR (c.library_id=a.library_id AND c.series=a.series AND a.series<>'')
   OR (c.provider=a.provider AND c.external_id=a.external_id AND a.external_id<>'' AND c.episode<>'' AND a.series<>'')
   OR link.id IS NOT NULL
   OR (length(a.stem)>=2 AND (starts_with(lower(coalesce(nullif(c.series,''),c.fields->>'title')),a.stem)
      OR starts_with(lower(coalesce(nullif(c.series,''),c.fields->>'title')),'剧场版 '||a.stem)
      OR starts_with(lower(coalesce(nullif(c.series,''),c.fields->>'title')),'劇場版 '||a.stem))))
), shortlist AS (
 SELECT id,season,episode,title,air,label,kind,primary_work,linked_relation,
   regexp_replace(path,'^.*/','') filename
 FROM candidates WHERE choice=1 ORDER BY primary_work DESC,air,id LIMIT 5001
)
SELECT coalesce(json_agg(s),'[]')::text AS data FROM shortlist s
