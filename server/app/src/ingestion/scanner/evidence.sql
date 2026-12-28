-- Use the existing catalogue name and original translation indexes to fetch
-- possible matches. Return every hit, including conflicts, in stable order.
WITH incoming(idx,path,title,reuse,tag) AS (
 VALUES ($3::integer, $4::text, $5::text, $6::boolean, $7::text)
), existing AS MATERIALIZED (
 SELECT c.id AS prior_id,c.path,c.fingerprint AS prior_fp,c.locked AS prior_locked,
   c.series AS prior_series,c.season AS prior_season,c.episode AS prior_episode,c.year AS prior_year,
   c.probe_present AS probed,c.problem AS prior_problem,
   NOT c.removed AND NOT c.held AND c.missing_since IS NULL AS active
 FROM mymedia.catalog_item c JOIN incoming i ON c.path=i.path
 WHERE c.library_id=$1::uuid ORDER BY c.id FOR UPDATE OF c
), files AS (
 SELECT i.*,s.trigger_kind,
   EXISTS(SELECT FROM mymedia.organize_rule WHERE library_id=$1::uuid) AS has_rule,
   old.prior_id IS NOT NULL AS known,old.prior_id,old.prior_fp,old.prior_locked,old.prior_series,old.prior_season,
   old.prior_episode,old.prior_year,old.probed,old.prior_problem,old.active
 FROM incoming i JOIN mymedia.scan s ON s.id=$2::uuid AND s.library_id=$1::uuid
 LEFT JOIN existing old ON old.path=i.path
)
SELECT f.idx,f.trigger_kind,f.has_rule,f.prior_id,f.prior_fp,f.prior_locked,f.prior_series,f.prior_season,
 f.prior_episode,f.prior_year,f.probed,f.prior_problem,f.active,c.id,c.provider,c.external_id,c.series,c.year,
 c.season,c.episode,c.meta_group_id,c.meta_date,c.held,c.problem,c.path
FROM files f LEFT JOIN LATERAL (
 SELECT c.* FROM mymedia.catalog_item c
 WHERE NOT f.known AND f.reuse AND c.library_id=$1::uuid AND NOT c.removed AND c.missing_since IS NULL
 AND (mymedia.catalog_names(c.series,c.meta_title,c.meta_original,c.meta_release_name,c.meta_aliases,c.meta_source_aliases)
      @> ARRAY[mymedia.name_key(f.title)]
      OR c.id IN (SELECT item_id FROM mymedia.catalog_translation WHERE field='title'
          AND length(mymedia.name_key(f.title))>=2 AND md5(mymedia.name_key(source_text))=md5(mymedia.name_key(f.title))
          AND mymedia.name_key(source_text)=mymedia.name_key(f.title)))
 UNION ALL
 SELECT c.* FROM mymedia.catalog_item c
 WHERE NOT f.known AND f.tag IS NOT NULL AND c.library_id=$1::uuid AND NOT c.removed AND c.missing_since IS NULL
   AND normalize(c.series,NFKC)=normalize(f.title,NFKC)
) c ON true ORDER BY f.idx,c.added_at,c.id
