WITH candidate AS (
 SELECT c.id, EXISTS(SELECT FROM mymedia.guide_episode g JOIN mymedia.anime_catalog a ON a.premiere=g.air
 WHERE g.provider=@{guide} AND g.external_id=c.external_id AND g.mapping=@{default_mapping}
 AND g.language=l.language AND g.season::text=c.season AND g.episode=@{premiere_episode}) AS premiere
 FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
)
UPDATE mymedia.catalog_item c SET refresh_at=now()
FROM mymedia.library l,candidate WHERE c.library_id=l.id AND NOT l.retired AND candidate.id=c.id
AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
AND c.claim IS NULL AND c.refresh_hold IS NULL AND c.refresh_failures=0
AND c.refresh_at>now() AND @{revisit:c}
