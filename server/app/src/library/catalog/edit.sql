WITH selected AS (
  SELECT c.* FROM mymedia.catalog_item c JOIN mymedia.library lib ON lib.id=c.library_id
  JOIN (VALUES ($4::uuid, $5::bigint, $6::text, $7::text, $8::text, $9::text))
    v(id,rev,path,work_key,season,episode) ON c.id=v.id
  AND CASE WHEN v.path IS NULL THEN c.revision=v.rev::bigint
    ELSE c.revision>=v.rev::bigint AND c.path=v.path AND c.season=v.season AND c.episode=v.episode
      AND mymedia.work_key(c.library_id,c.series,c.year,c.id)=v.work_key END
  WHERE c.library_id=$1::uuid AND NOT c.removed AND (lib.kind NOT IN ('music','novel','comic') OR $3 IN ('edit','confirm','recheck')) ORDER BY c.id FOR UPDATE OF c
), targets AS (
  SELECT c.id FROM mymedia.catalog_item c JOIN selected s ON
  (c.id=s.id OR ($2 IN ('series','season') AND c.series=s.series AND c.year=s.year AND ($2='series' OR c.season=s.season)))
  WHERE c.library_id=$1::uuid AND NOT c.removed
)
SELECT c.id,c.provider,c.external_id,c.locked
FROM mymedia.catalog_item c WHERE c.id IN (SELECT id FROM targets)
  AND ($3<>'confirm' OR (c.held AND c.missing_since IS NOT NULL))
ORDER BY c.id FOR UPDATE OF c
