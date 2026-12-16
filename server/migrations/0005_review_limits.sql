ALTER TABLE mymedia.deep_schedule ADD COLUMN mib_per_second integer NOT NULL DEFAULT 0
 CHECK (mib_per_second BETWEEN 0 AND 1024);

-- A season may have its own subject. Never infer it from a series-wide IMDb ID.
CREATE FUNCTION mymedia.subject_id(source text, external text, metadata jsonb)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT CASE WHEN source='bangumi' THEN nullif(external,'')
             ELSE nullif(metadata->>'bangumiId','') END
$$;
CREATE INDEX catalog_subject ON mymedia.catalog(mymedia.subject_id(provider,external_id,fields))
 WHERE NOT removed AND mymedia.subject_id(provider,external_id,fields) IS NOT NULL;
CREATE VIEW mymedia.anime_links AS
 SELECT DISTINCT ON (subject,id) subject,id,relation FROM (
 SELECT subject,id,relation,0 AS priority FROM mymedia.related_anime
 UNION ALL
 SELECT id,subject,CASE relation WHEN '前传' THEN '续作' WHEN '续作' THEN '前传' ELSE '关联作品' END,1
 FROM mymedia.related_anime
 ) links ORDER BY subject,id,priority;
ALTER TABLE mymedia.deep_schedule ADD COLUMN cron text NOT NULL DEFAULT '';
