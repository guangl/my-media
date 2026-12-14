CREATE TABLE mymedia.upgrade_log (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    previous integer NOT NULL, target integer NOT NULL, build text NOT NULL,
    started timestamptz NOT NULL DEFAULT transaction_timestamp(),
    finished timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE mymedia.guide (
    provider text NOT NULL, external_id text NOT NULL, language text NOT NULL,
    mapping text NOT NULL, entries jsonb NOT NULL, updated timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(provider,external_id,language,mapping)
);
CREATE TABLE mymedia.episode_override (
    library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
    series text NOT NULL, year text NOT NULL, season integer NOT NULL, episode integer NOT NULL,
    action text NOT NULL CHECK(action IN ('ignore','expected','present')),
    PRIMARY KEY(library_id,series,year,season,episode)
);
-- A season group and the default TMDB ordering can coexist in a library.
-- Bangumi subjects use the season assigned to the local file.
CREATE VIEW mymedia.episode_inventory AS
WITH sources AS (
    SELECT DISTINCT c.library_id,c.series,c.year,c.provider,c.external_id,l.language,
      CASE WHEN c.provider='bangumi' THEN c.season ELSE coalesce(c.fields->>'groupId','') END mapping
    FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
    WHERE NOT c.removed AND c.series<>'' AND c.episode<>'' AND c.external_id<>''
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
    FROM mymedia.catalog WHERE NOT removed AND missing_since IS NULL AND NOT held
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


ALTER TABLE mymedia.library
 ADD COLUMN retired boolean NOT NULL DEFAULT false, ADD COLUMN cover bytea,
 DROP CONSTRAINT library_roots_check,
 ADD CHECK ((retired AND cardinality(roots)=0) OR (NOT retired AND cardinality(roots) BETWEEN 1 AND 32));
CREATE TABLE mymedia.hidden_work(
 library_id uuid NOT NULL REFERENCES mymedia.library, identity text PRIMARY KEY,
 title text NOT NULL, added timestamptz NOT NULL DEFAULT now()
);
CREATE FUNCTION mymedia.keep_hidden() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NOT NEW.removed AND EXISTS(SELECT 1 FROM mymedia.hidden_work
   WHERE identity=mymedia.work_key(NEW.library_id,NEW.series,NEW.year,NEW.id)) THEN
   NEW.removed:=true;
   NEW.refresh_at:=NULL;
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER keep_hidden BEFORE INSERT OR UPDATE OF removed,series,year ON mymedia.catalog
 FOR EACH ROW EXECUTE FUNCTION mymedia.keep_hidden();
CREATE TABLE mymedia.file_plan (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(), library_id uuid NOT NULL REFERENCES mymedia.library,
 created timestamptz NOT NULL DEFAULT now(), updated timestamptz NOT NULL DEFAULT now(),
 intent jsonb NOT NULL, manifest jsonb NOT NULL, completed jsonb NOT NULL DEFAULT '[]',
 status text NOT NULL DEFAULT 'preview', message text NOT NULL DEFAULT '',
 undo_of uuid REFERENCES mymedia.file_plan
);
CREATE INDEX file_plan_history ON mymedia.file_plan(library_id,updated DESC);
CREATE UNIQUE INDEX file_plan_busy ON mymedia.file_plan(library_id) WHERE status='running';
CREATE TABLE mymedia.file_digest (
 item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 fingerprint text NOT NULL, digest text NOT NULL, links bigint NOT NULL
);
CREATE VIEW mymedia.review_file AS
 SELECT c.id,c.library_id,c.root,c.path,c.fingerprint,c.series,c.year,c.season,c.episode,c.problem,
 c.media_info,c.revision,d.digest,d.links,
 split_part(c.fingerprint,':',1)||':'||split_part(c.fingerprint,':',2) AS inode,
 split_part(c.fingerprint,':',3) AS bytes
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.file_digest d ON d.item_id=c.id AND d.fingerprint=c.fingerprint
 WHERE NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND NOT l.retired
 AND l.kind IN ('movie','series','anime','documentary') AND c.root=ANY(l.roots)
 AND split_part(c.fingerprint,':',3) ~ '^[1-9][0-9]*$';
CREATE TABLE mymedia.event_policy (
 singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
 days integer NOT NULL DEFAULT 30 CHECK (days BETWEEN 1 AND 365),
 mib integer NOT NULL DEFAULT 32 CHECK (mib BETWEEN 1 AND 1024),
 trimmed timestamptz
);
INSERT INTO mymedia.event_policy DEFAULT VALUES;
CREATE TABLE mymedia.event_log (
 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 created timestamptz NOT NULL DEFAULT clock_timestamp(),
 category text NOT NULL, subject uuid NOT NULL, message text NOT NULL, warning boolean NOT NULL
);
CREATE INDEX event_category ON mymedia.event_log(category,id DESC);
CREATE INDEX event_date ON mymedia.event_log(created);
CREATE FUNCTION mymedia.capture_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 CASE TG_TABLE_NAME
 WHEN 'scan' THEN
   IF TG_OP='INSERT' OR NEW.status<>OLD.status THEN
     INSERT INTO mymedia.event_log(category,subject,message,warning)
      VALUES('scan',NEW.id,NEW.status,NEW.status='failed');
   END IF;
 WHEN 'file_plan' THEN
   IF NEW.status<>OLD.status AND NEW.manifest->>'action' IS NOT NULL THEN
     INSERT INTO mymedia.event_log(category,subject,message,warning)
      VALUES('files',NEW.id,NEW.manifest->>'action'||' '||NEW.status,NEW.status IN ('stopped','interrupted'));
   END IF;
 WHEN 'catalog_log' THEN
   INSERT INTO mymedia.event_log(category,subject,message,warning)
     VALUES('metadata',NEW.item_id,'资料变更',false);
 WHEN 'play_session' THEN
   INSERT INTO mymedia.event_log(category,subject,message,warning)
     VALUES('playback',NEW.id,'创建播放会话',false);
 END CASE;
 RETURN NULL;
END $$;
CREATE TRIGGER log_scan AFTER INSERT OR UPDATE OF status ON mymedia.scan FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE TRIGGER log_files AFTER UPDATE OF status ON mymedia.file_plan FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE TRIGGER log_metadata AFTER INSERT ON mymedia.catalog_log FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE TRIGGER log_play AFTER INSERT ON mymedia.play_session FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE FUNCTION mymedia.trim_events() RETURNS void LANGUAGE plpgsql AS $$
DECLARE cap bigint; age_days integer;
BEGIN
 UPDATE mymedia.event_policy SET trimmed=now()
 WHERE trimmed IS NULL OR trimmed<now()-interval '5 minutes'
 RETURNING mib*1048576,days INTO cap,age_days;
 IF NOT FOUND THEN RETURN; END IF;
 DELETE FROM mymedia.event_log WHERE created<now()-make_interval(days=>age_days);
 DELETE FROM mymedia.event_log WHERE id <= (
    SELECT id FROM (
     SELECT id,sum(pg_column_size(e)) OVER (ORDER BY id DESC) volume FROM mymedia.event_log e
    ) t WHERE volume>cap ORDER BY id DESC LIMIT 1
 );
END $$;
CREATE TABLE mymedia.deep_check (
 item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 fingerprint text NOT NULL, due timestamptz NOT NULL, updated timestamptz NOT NULL DEFAULT now(),
 status text NOT NULL DEFAULT 'queued', lease uuid, findings jsonb NOT NULL DEFAULT '[]'
);
CREATE UNIQUE INDEX deep_single ON mymedia.deep_check(status) WHERE status='running';
CREATE INDEX deep_pending ON mymedia.deep_check(due) WHERE status='queued';
UPDATE mymedia.schema_version SET version=11 WHERE singleton;
