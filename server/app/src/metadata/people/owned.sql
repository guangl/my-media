SELECT c.meta_media_type AS media_type,l.kind,c.external_id,
        c.id, c.season, c.episode, c.held OR c.root=ANY(l.unavailable) AS unavailable,
        f.identity IS NOT NULL AS favorite
 FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.favorite f ON f.kind='work'
      AND f.identity=mymedia.work_key(c.library_id,c.series,c.year,c.id)
 WHERE c.provider=$2 AND c.external_id=ANY($1)
   AND NOT c.removed AND c.missing_since IS NULL
