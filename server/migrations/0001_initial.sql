-- Run once in an isolated MyMedia database, inside a transaction.
CREATE SCHEMA mymedia;
CREATE TABLE mymedia.schema_version (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 version integer NOT NULL
);
INSERT INTO mymedia.schema_version(version) VALUES(1);

CREATE TABLE mymedia.publish_state (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    watermark bigint NOT NULL DEFAULT 0 CHECK (watermark >= 0)
);
INSERT INTO mymedia.publish_state DEFAULT VALUES;
CREATE TABLE mymedia.outbox (
    event_id uuid PRIMARY KEY,
    object_id uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    operation text NOT NULL CHECK (operation IN ('upsert', 'delete')),
    queued_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    published bigint UNIQUE CHECK (published > 0),
    UNIQUE (object_id,revision)
);
CREATE INDEX outbox_pending ON mymedia.outbox(queued_at,event_id) WHERE published IS NULL;

-- One publisher at a time. Mark rows and advance the watermark atomically.
CREATE FUNCTION mymedia.publish_batch(batch_limit integer) RETURNS bigint
LANGUAGE plpgsql AS $$
DECLARE
    last_seq bigint;
    affected bigint;
BEGIN
    IF batch_limit IS NULL OR batch_limit NOT BETWEEN 1 AND 1000 THEN
        RAISE EXCEPTION 'batch size must be between 1 and 1000';
    END IF;
    SELECT watermark INTO STRICT last_seq FROM mymedia.publish_state WHERE singleton FOR UPDATE;
    WITH pending AS (
        SELECT event_id,queued_at FROM mymedia.outbox
        WHERE published IS NULL ORDER BY queued_at,event_id LIMIT batch_limit
    ), numbered AS (
        SELECT event_id,row_number() OVER (ORDER BY queued_at,event_id) AS seq FROM pending
    )
    UPDATE mymedia.outbox o SET published = last_seq+n.seq
    FROM numbered n WHERE o.event_id=n.event_id;
    GET DIAGNOSTICS affected = ROW_COUNT;
    IF affected > 0 THEN
        UPDATE mymedia.publish_state SET watermark=last_seq+affected WHERE singleton;
    END IF;
    RETURN last_seq+affected;
END $$;

CREATE TABLE mymedia.settings (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 server_name text NOT NULL,
 cache_gib integer NOT NULL CHECK (cache_gib BETWEEN 1 AND 65536),
 scan_limit integer NOT NULL DEFAULT 1 CHECK (scan_limit BETWEEN 1 AND 4)
);
CREATE TABLE mymedia.library (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
 name text UNIQUE NOT NULL,
 kind text NOT NULL CHECK(kind IN ('movie','series','anime','documentary','music','novel','comic')),
 language text NOT NULL,
 roots text[] NOT NULL,
 created_at timestamptz NOT NULL DEFAULT now(),
 cron text NOT NULL DEFAULT '',
 next_scan timestamptz,
 naming text NOT NULL DEFAULT '{title}',
 idle_only boolean NOT NULL DEFAULT false,
 unavailable text[] NOT NULL DEFAULT '{}',
 provider text NOT NULL DEFAULT 'local',
 rules jsonb NOT NULL DEFAULT '{}',
 dirty_at timestamptz,
 reconcile_at timestamptz NOT NULL DEFAULT now()+interval '6 hours',
 rules_version bigint NOT NULL DEFAULT 1,
 retired boolean NOT NULL DEFAULT false, cover bytea,
 CHECK ((retired AND cardinality(roots)=0) OR (NOT retired AND cardinality(roots) BETWEEN 1 AND 32))
);
CREATE TABLE mymedia.media (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), library_id uuid NOT NULL REFERENCES mymedia.library);
CREATE TABLE mymedia.edition (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), media_id uuid NOT NULL REFERENCES mymedia.media);
CREATE TABLE mymedia.media_file (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), edition_id uuid NOT NULL REFERENCES mymedia.edition, path text NOT NULL);

CREATE TABLE mymedia.scan (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
 library_id uuid NOT NULL REFERENCES mymedia.library,
 status text NOT NULL DEFAULT 'queued' CHECK(status IN ('queued','running','paused','failed','completed','cancelled')),
 priority integer NOT NULL DEFAULT 0,
 files integer NOT NULL DEFAULT 0,
 reason text NOT NULL DEFAULT '',
 attempts integer NOT NULL DEFAULT 0,
 lease uuid,
 expires timestamptz,
 created_at timestamptz NOT NULL DEFAULT now(),
 updated timestamptz NOT NULL DEFAULT now(),
 retry_at timestamptz,
 retries integer NOT NULL DEFAULT 0 CHECK (retries >= 0),
 depends_on uuid REFERENCES mymedia.scan(id),
 trigger_kind text NOT NULL DEFAULT 'initial',
 completed_roots integer NOT NULL DEFAULT 0,
 checkpoint_files integer NOT NULL DEFAULT 0,
 speed double precision NOT NULL DEFAULT 0,
 expected integer NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX active_scan ON mymedia.scan(library_id) WHERE status IN ('queued','running','paused');
CREATE INDEX scan_ready ON mymedia.scan(priority DESC,created_at) WHERE status IN ('queued','running');
CREATE INDEX scan_recent ON mymedia.scan(updated DESC, id);

CREATE INDEX scan_by_library ON mymedia.scan(library_id,created_at DESC);
CREATE TABLE mymedia.services (
 provider text PRIMARY KEY, endpoint text NOT NULL, username text NOT NULL, secret text NOT NULL
);

CREATE INDEX file_path ON mymedia.media_file(path);
-- Excluded short clips have no catalog entry. Remember them across reconciliations.
CREATE TABLE mymedia.short_file (
 library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
 root text NOT NULL, path text NOT NULL, fingerprint text NOT NULL,
 PRIMARY KEY(library_id,path)
);
-- A physical file can own multiple tracks, chapters or pages. Keep the index
-- separate from user-editable metadata and replace it atomically on rescan.
CREATE TABLE mymedia.catalog (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
 library_id uuid NOT NULL REFERENCES mymedia.library,
 root text NOT NULL, path text NOT NULL, fingerprint text NOT NULL,
 series text NOT NULL, season text NOT NULL, episode text NOT NULL,
 year text NOT NULL, technical text NOT NULL, problem text NOT NULL,
 provider text NOT NULL, external_id text NOT NULL DEFAULT '',
 fields jsonb NOT NULL DEFAULT '{}', locked text[] NOT NULL DEFAULT '{}',
 revision bigint NOT NULL DEFAULT 1,
 missing_since timestamptz, held boolean NOT NULL DEFAULT false,
 removed boolean NOT NULL DEFAULT false,
 refresh_at timestamptz, claim uuid, claimed_until timestamptz,
 force_refresh boolean NOT NULL DEFAULT false, note text NOT NULL DEFAULT '',
 thumbnail text NOT NULL DEFAULT '',
 UNIQUE(library_id,path),
 contents jsonb NOT NULL DEFAULT '[]'
 CHECK (jsonb_typeof(contents)='array'),
 added_at timestamptz NOT NULL DEFAULT now(),
 changed_at timestamptz NOT NULL DEFAULT now(),
 media_info jsonb,
 manual_cut uuid
);
CREATE INDEX catalog_root ON mymedia.catalog(library_id,root);
CREATE INDEX catalog_page ON mymedia.catalog(library_id,id) WHERE NOT removed;
CREATE INDEX catalog_due ON mymedia.catalog(refresh_at) WHERE refresh_at IS NOT NULL;
CREATE INDEX catalog_series ON mymedia.catalog(library_id,series,season);
CREATE TABLE mymedia.catalog_log(
 item_id uuid NOT NULL REFERENCES mymedia.catalog,
 created_at timestamptz NOT NULL DEFAULT now(), message text NOT NULL
);
CREATE INDEX catalog_log_item ON mymedia.catalog_log(item_id,created_at DESC);
CREATE FUNCTION mymedia.catalog_changed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE edition uuid;
BEGIN
 IF TG_OP='INSERT' THEN
   INSERT INTO mymedia.media(id,library_id) VALUES(NEW.id,NEW.library_id);
   INSERT INTO mymedia.edition(media_id) VALUES(NEW.id) RETURNING id INTO edition;
   INSERT INTO mymedia.media_file(edition_id,path) VALUES(edition,NEW.path);
 ELSIF NEW.revision=OLD.revision THEN
   RETURN NEW;
 END IF;
 INSERT INTO mymedia.outbox(event_id,object_id,revision,operation)
 VALUES(gen_random_uuid(),NEW.id,NEW.revision,CASE WHEN NEW.removed THEN 'delete' ELSE 'upsert' END);
 IF NEW.note<>'' THEN
   INSERT INTO mymedia.catalog_log(item_id,message) VALUES(NEW.id,NEW.note);
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER record_change AFTER INSERT OR UPDATE ON mymedia.catalog
 FOR EACH ROW EXECUTE FUNCTION mymedia.catalog_changed();

-- Keep the stable file identity even when metadata or titles are corrected.
-- Only group sibling files differing by a known quality suffix. Edition labels
-- (including those following a quality tag) remain part of the key.
CREATE FUNCTION mymedia.watch_key(lib uuid, path text) RETURNS text
IMMUTABLE STRICT LANGUAGE sql AS $$
 SELECT lib::text || '/' || regexp_replace(
   regexp_replace(path, '\.[^./]+$', ''),
   '[ ._-]+(4320p|2160p|1080p|720p|480p|4k|8k|hdr(10)?|sdr|hevc|av1|[hx]26[45])(?=[ ._-]|$)', '', 'gi')
$$;
CREATE INDEX catalog_watch_key ON mymedia.catalog(mymedia.watch_key(library_id,path));
CREATE TABLE mymedia.play_session (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
 file_id uuid NOT NULL REFERENCES mymedia.media_file,
 started_at timestamptz NOT NULL DEFAULT now(),
 item_id uuid REFERENCES mymedia.catalog,
 watch_key text,
 device text NOT NULL DEFAULT '',
 duration float8 NOT NULL DEFAULT 0,
 position float8 NOT NULL DEFAULT 0,
 elapsed float8 NOT NULL DEFAULT 0,
 sequence bigint NOT NULL DEFAULT 0,
 watched boolean NOT NULL DEFAULT false,
 updated timestamptz NOT NULL DEFAULT now(),
 speed float8 NOT NULL DEFAULT 1,
 audio text NOT NULL DEFAULT '',
 subtitle text NOT NULL DEFAULT '',
 hidden boolean NOT NULL DEFAULT false
);
CREATE INDEX viewing_by_time ON mymedia.play_session(started_at DESC,id DESC) WHERE sequence>0 AND NOT hidden;
CREATE INDEX viewing_by_cut ON mymedia.play_session(watch_key,started_at DESC);
CREATE TABLE mymedia.resume (
 watch_key text PRIMARY KEY,
 item_id uuid NOT NULL REFERENCES mymedia.catalog,
 session uuid REFERENCES mymedia.play_session,
 started timestamptz NOT NULL,
 updated timestamptz NOT NULL DEFAULT now(),
 position float8 NOT NULL DEFAULT 0,
 watched boolean NOT NULL DEFAULT false,
 speed float8 NOT NULL DEFAULT 1,
 audio text NOT NULL DEFAULT '',
 subtitle text NOT NULL DEFAULT '',
 dismissed timestamptz
);

-- Resolve the logical cut through catalog at read time so renames keep bookmarks.
CREATE TABLE mymedia.bookmark (
    id uuid PRIMARY KEY,
    item_id uuid NOT NULL REFERENCES mymedia.catalog,
    start_seconds float8 NOT NULL CHECK(start_seconds >= 0 AND start_seconds < 'Infinity'),
    end_seconds float8 NOT NULL CHECK(end_seconds = 0 OR
        (end_seconds > start_seconds AND end_seconds < 'Infinity')),
    name text NOT NULL DEFAULT '',
    note text NOT NULL DEFAULT '',
    revision integer NOT NULL DEFAULT 1,
    removed boolean NOT NULL DEFAULT false,
    created timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX bookmark_item ON mymedia.bookmark(item_id, start_seconds, id) WHERE NOT removed;
CREATE INDEX bookmark_recent ON mymedia.bookmark(created DESC, id DESC) WHERE NOT removed;

CREATE TABLE mymedia.playlist (
 id uuid PRIMARY KEY, title text NOT NULL, summary text NOT NULL, cover_id uuid,
 items uuid[] NOT NULL, pinned boolean NOT NULL, current_id uuid, revision integer NOT NULL DEFAULT 1,
 updated timestamptz NOT NULL DEFAULT now(), deleted boolean NOT NULL DEFAULT false
);
CREATE TABLE mymedia.favorite (
 kind text NOT NULL CHECK(kind IN ('work','person','character')),
 identity text NOT NULL, name text NOT NULL, item_id uuid, added timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(kind,identity)
);
CREATE FUNCTION mymedia.work_key(lib uuid, series text, year text, item uuid)
RETURNS text IMMUTABLE STRICT LANGUAGE sql AS $$
 SELECT lib::text||'/'||CASE WHEN series='' THEN item::text ELSE md5(series||'/'||year) END
$$;


CREATE FUNCTION mymedia.record_change_time() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF (NEW.fingerprint,NEW.series,NEW.episode,NEW.fields,NEW.removed)
     IS DISTINCT FROM (OLD.fingerprint,OLD.series,OLD.episode,OLD.fields,OLD.removed)
 THEN NEW.changed_at:=now(); END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER shelf_updated BEFORE UPDATE ON mymedia.catalog FOR EACH ROW EXECUTE FUNCTION mymedia.record_change_time();
CREATE INDEX catalog_recent ON mymedia.catalog(added_at DESC,id) WHERE NOT removed;
CREATE INDEX catalog_updates ON mymedia.catalog(changed_at DESC,id) WHERE NOT removed;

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
 status text NOT NULL DEFAULT 'queued', lease uuid, findings jsonb NOT NULL DEFAULT '[]',
 automatic boolean NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX deep_single ON mymedia.deep_check(status) WHERE status='running';
CREATE INDEX deep_pending ON mymedia.deep_check(due) WHERE status='queued';

-- Provider data is shared by language. Local membership never modifies catalog identity.
CREATE TABLE mymedia.collection_source (
  external_id text NOT NULL, language text NOT NULL,
  title text NOT NULL, poster text NOT NULL, backdrop text NOT NULL, summary text NOT NULL,
  parts jsonb NOT NULL, updated timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY(external_id,language)
);
CREATE TABLE mymedia.collection_settings (
  library_id uuid PRIMARY KEY REFERENCES mymedia.library ON DELETE CASCADE,
  revision bigint NOT NULL DEFAULT 0, collapsed boolean NOT NULL DEFAULT true,
  edits jsonb NOT NULL DEFAULT '{}'
);
CREATE TABLE mymedia.deep_schedule (
  library_id uuid PRIMARY KEY REFERENCES mymedia.library ON DELETE CASCADE,
  days integer NOT NULL CHECK(days IN (0,1,7)), due timestamptz,
  rate integer NOT NULL CHECK(rate BETWEEN 1 AND 3),
  revision bigint NOT NULL DEFAULT 1
);

CREATE FUNCTION mymedia.cut_key(lib uuid, path text, manual_cut uuid) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
 SELECT coalesce('cut:'||manual_cut::text,mymedia.watch_key(lib,path))
$$;
CREATE INDEX catalog_cut ON mymedia.catalog(mymedia.cut_key(library_id,path,manual_cut));
CREATE TABLE mymedia.preferred_version (
 item_id uuid REFERENCES mymedia.catalog ON DELETE CASCADE,
 device text NOT NULL, chosen timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(item_id,device)
);
CREATE TABLE mymedia.skip_policy (
 library_id uuid REFERENCES mymedia.library ON DELETE CASCADE,
 series text NOT NULL, year text NOT NULL, revision bigint NOT NULL,
 opening text NOT NULL, ending text NOT NULL,
 PRIMARY KEY(library_id,series,year)
);
CREATE TABLE mymedia.skip_marks (
 item_id uuid REFERENCES mymedia.catalog ON DELETE CASCADE,
 version text NOT NULL, marks jsonb NOT NULL,
 PRIMARY KEY(item_id,version)
);

CREATE TABLE mymedia.segment_analysis (
 item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 version text NOT NULL,
 peer_id uuid NOT NULL REFERENCES mymedia.catalog ON DELETE CASCADE,
 peer_version text NOT NULL,
 status text NOT NULL CHECK(status IN ('queued','running','done','failed')),
 updated timestamptz NOT NULL DEFAULT now(),
 lease uuid,
 candidates jsonb NOT NULL DEFAULT '[]'
);
CREATE INDEX segment_queue ON mymedia.segment_analysis(updated) WHERE status IN ('queued','running');

CREATE TABLE mymedia.subtitle_job (
 item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 version text NOT NULL,
 review boolean NOT NULL DEFAULT false,
 status text NOT NULL CHECK(status IN ('queued','running','failed','done')),
 updated timestamptz NOT NULL DEFAULT now(),
 lease uuid,
 attempt integer NOT NULL DEFAULT 0,
 stage text NOT NULL DEFAULT '',
 digest text,
 detail text NOT NULL DEFAULT ''
);
CREATE INDEX subtitle_queue ON mymedia.subtitle_job(updated) WHERE status IN ('queued','running');
CREATE TABLE mymedia.appearance(
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 revision bigint NOT NULL DEFAULT 0,
 settings jsonb
);
INSERT INTO mymedia.appearance DEFAULT VALUES;
CREATE TABLE mymedia.work_limit (
 kind text PRIMARY KEY,
 slots integer NOT NULL DEFAULT 1 CHECK (slots IN (0,1)),
 cooldown integer NOT NULL DEFAULT 0 CHECK (cooldown BETWEEN 0 AND 3600),
 revision bigint NOT NULL DEFAULT 0
);
INSERT INTO mymedia.work_limit(kind) VALUES ('subtitle'),('segment'),('deep'),('file');
CREATE INDEX subtitle_recent ON mymedia.subtitle_job(updated DESC);
CREATE INDEX segment_recent ON mymedia.segment_analysis(updated DESC);
CREATE INDEX deep_recent ON mymedia.deep_check(updated DESC);
CREATE INDEX file_recent ON mymedia.file_plan(updated DESC) WHERE status<>'preview';
CREATE FUNCTION mymedia.work_ready(category text) RETURNS boolean LANGUAGE sql STABLE AS $$
 SELECT slots=1 AND (cooldown=0 OR coalesce(
   CASE category
    WHEN 'subtitle' THEN (SELECT max(updated) FROM mymedia.subtitle_job WHERE status IN ('failed','done'))
    WHEN 'segment' THEN (SELECT max(updated) FROM mymedia.segment_analysis WHERE status IN ('failed','done'))
    WHEN 'deep' THEN (SELECT max(updated) FROM mymedia.deep_check WHERE status IN ('failed','done'))
    WHEN 'file' THEN (SELECT max(updated) FROM mymedia.file_plan WHERE status NOT IN ('running','preview'))
   END <= now()-make_interval(secs=>cooldown),true))
 FROM mymedia.work_limit WHERE kind=category
$$;
