-- TMDB movie and TV identifiers are independent. Do not infer ownership from titles.
WITH candidates AS (
 SELECT (CASE WHEN c.fields->>'mediaType' IN ('movie','tv') THEN c.fields->>'mediaType'
           WHEN l.kind='movie' OR (l.kind='documentary' AND c.season='') THEN 'movie'
           ELSE 'tv' END) || ':' || c.external_id AS identity,
        c.id, c.season, c.episode, c.held OR c.root=ANY(l.unavailable) AS unavailable,
        f.identity IS NOT NULL AS favorite
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.favorite f ON f.kind='work'
      AND f.identity=mymedia.work_key(c.library_id,c.series,c.year,c.id)
 WHERE c.provider='tmdb' AND c.external_id=ANY($1)
   AND NOT c.removed AND c.missing_since IS NULL
)
SELECT DISTINCT ON (identity)
  json_build_array(identity,id,bool_or(favorite) OVER (PARTITION BY identity))::text AS data
FROM candidates
ORDER BY identity, unavailable, favorite DESC, length(season), season, length(episode), episode, id
