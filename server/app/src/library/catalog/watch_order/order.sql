-- Title matching offers candidates for review. It never modifies library associations.
WITH links AS (
 SELECT DISTINCT ON (subject,id) subject,id,relation FROM (
 SELECT subject,id,relation,0 AS priority FROM mymedia.related_anime
 UNION ALL SELECT id,subject,@{reverse},1 FROM mymedia.related_anime
 ) pairs ORDER BY subject,id,priority
), anchor AS (
 SELECT id,series,library_id,provider,external_id,@{subject} subject,
  lower(trim(regexp_replace(coalesce(nullif(series,''),meta_title),
    @{stem}, '', 'gi'))) stem
 FROM mymedia.catalog_item WHERE id=$1::uuid AND NOT removed
), candidates AS (
 SELECT c.id,c.path,c.season,c.episode,c.year,c.series,c.library_id,
 coalesce(nullif(c.meta_title,''),nullif(c.series,''),c.path) title,
 coalesce(c.episode_air_date::text,nullif(c.meta_date,''),nullif(c.year,'')) air,
 coalesce(c.meta_episode_title,'') label,l.kind,link.relation linked_relation,
 @{primary} AS primary_work,
 row_number() OVER (PARTITION BY c.library_id,c.series,c.year,c.season,c.episode,
   CASE WHEN c.episode='' THEN mymedia.cut_key(c.library_id,c.path,c.manual_cut) ELSE '' END
   ORDER BY (c.id=a.id) DESC,c.path,c.id) AS choice
 FROM anchor a CROSS JOIN mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
 LEFT JOIN links link ON link.subject=a.subject AND link.id=@{subject:c}
 WHERE NOT c.removed AND NOT l.retired AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
 AND NOT c.root=ANY(l.unavailable) AND l.kind IN (@{watch_kinds}) AND @{candidate}
), shortlist AS (
 SELECT id,season,episode,title,air,label,kind,primary_work,linked_relation,
   regexp_replace(path,'^.*/','') filename
 FROM candidates WHERE choice=1 ORDER BY primary_work DESC,air,id LIMIT 5001
)
SELECT * FROM shortlist ORDER BY primary_work DESC,air,id
