-- Keep malformed provider dates bounded. Valid dates have exactly ten characters.
CREATE INDEX catalog_air_day ON mymedia.catalog (left(coalesce(fields->>'episodeAirDate',''), 11))
WHERE NOT removed AND NOT held AND missing_since IS NULL AND episode<>'' AND problem='';

-- Match the work representative chosen by the added_desc grid.
CREATE INDEX catalog_work_added ON mymedia.catalog
(library_id, (coalesce(nullif(series,''),id::text)), year, added_at DESC, id)
INCLUDE (series) WHERE NOT removed;

-- Cover the homepage windows without reading the full metadata rows.
CREATE INDEX catalog_home_work ON mymedia.catalog
(library_id,series,year,(CASE WHEN series='' THEN id END),added_at DESC,id)
INCLUDE (season,episode) WHERE NOT removed;
