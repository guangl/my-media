-- Inspect eligible videos, including files without a subscription.
-- Keep episodes of one season adjacent for reuse of provider results.
SELECT c.id::text AS data
FROM mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
WHERE NOT c.removed AND NOT l.retired AND NOT c.held AND c.missing_since IS NULL
  AND @{quality_scope}
  AND l.kind=ANY($1::text[])
  AND c.problem=''
ORDER BY (l.kind=@{priority_kind}) DESC, c.series,c.season,c.episode,c.id
