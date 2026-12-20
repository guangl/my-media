CREATE INDEX IF NOT EXISTS catalog_work_identity ON mymedia.catalog (library_id,(coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),mymedia.work_key(library_id,series,year,id)))) WHERE NOT removed;

-- Keep large JSON, file paths and regular expressions out of repeated library reads.
CREATE VIEW mymedia.catalog_card_source AS
SELECT id,library_id,series,year,season,episode,provider,external_id,
       coalesce(nullif(series,''),path) AS name,
       coalesce(nullif(fields->>'title',''),nullif(series,''),'') AS title,
       substring(path from '(?i)\[tmdbid=([0-9]+)\]') AS tag,
       coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
                mymedia.work_key(library_id,series,year,id)) AS identity,
       mymedia.subject_id(provider,external_id,fields) AS subject,
       coalesce(fields->>'groupId','') AS mapping,
       thumbnail,root,missing_since,held,problem<>'' AS broken,
       claim IS NOT NULL AS active,refresh_at
FROM mymedia.catalog WHERE NOT removed;

LOCK TABLE mymedia.catalog IN SHARE ROW EXCLUSIVE MODE;
CREATE TABLE mymedia.catalog_card AS SELECT * FROM mymedia.catalog_card_source;
ALTER TABLE mymedia.catalog_card ADD PRIMARY KEY(id);
CREATE INDEX card_library ON mymedia.catalog_card(library_id);
CREATE INDEX card_subject ON mymedia.catalog_card(subject) WHERE subject IS NOT NULL;
CREATE FUNCTION mymedia.sync_catalog_card() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        DELETE FROM mymedia.catalog_card WHERE id=OLD.id;
    END IF;
    IF TG_OP <> 'DELETE' AND NOT NEW.removed THEN
        INSERT INTO mymedia.catalog_card SELECT * FROM mymedia.catalog_card_source WHERE id=NEW.id;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER sync_catalog_card AFTER INSERT OR DELETE OR UPDATE OF
    library_id,series,year,season,episode,provider,external_id,fields,path,thumbnail,root,
    missing_since,held,problem,claim,refresh_at,removed
ON mymedia.catalog FOR EACH ROW EXECUTE FUNCTION mymedia.sync_catalog_card();

CREATE OR REPLACE VIEW mymedia.episode_inventory AS
WITH sources AS (
    SELECT DISTINCT c.library_id,c.series,c.year,c.provider,c.external_id,l.language,
      CASE WHEN c.provider='bangumi' THEN c.season ELSE c.mapping END mapping
    FROM mymedia.catalog_card c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.series<>'' AND c.episode<>'' AND c.external_id<>''
), planned AS (
    SELECT s.library_id,s.series,s.year,e.*,g.updated
    FROM sources s JOIN mymedia.guide g USING(provider,external_id,language,mapping)
    CROSS JOIN LATERAL jsonb_to_recordset(g.entries)
       e(season int,episode int,air date,title text,summary text)
    UNION ALL
    SELECT library_id,series,year,season,episode,NULL,'','',NULL
    FROM mymedia.episode_override WHERE action='expected'
), episodes AS (
    SELECT DISTINCT ON (library_id,series,year,season,episode) * FROM planned
    ORDER BY library_id,series,year,season,episode,updated DESC NULLS LAST,title
), local AS (
    SELECT library_id,series,year,season::int,episode::int,count(*) versions
    FROM mymedia.catalog_card WHERE missing_since IS NULL AND NOT held
      AND season ~ '^[0-9]{1,5}$' AND episode ~ '^[0-9]{1,5}$'
    GROUP BY 1,2,3,4,5
)
SELECT e.*,coalesce(l.versions,0) versions,o.action,
    w.action IS NOT NULL AS work_ignore, s.action IS NOT NULL AS season_ignore,
    CASE WHEN w.action IS NOT NULL OR s.action IS NOT NULL OR o.action='ignore' THEN 'ignored'
         WHEN l.versions>0 OR o.action='present' THEN 'present'
         WHEN o.action='expected' THEN 'missing'
         WHEN e.air IS NULL THEN 'unknown'
         WHEN e.air>(now() AT TIME ZONE 'Asia/Shanghai')::date THEN 'upcoming'
         ELSE 'missing' END AS state
FROM episodes e LEFT JOIN local l USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override o USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override w ON (w.library_id,w.series,w.year,w.season,w.episode)=(e.library_id,e.series,e.year,-1,0)
LEFT JOIN mymedia.episode_override s ON (s.library_id,s.series,s.year,s.season,s.episode)=(e.library_id,e.series,e.year,e.season,0);
