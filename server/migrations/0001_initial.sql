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
 roots text[] NOT NULL CHECK(cardinality(roots) BETWEEN 1 AND 32),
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
 rules_version bigint NOT NULL DEFAULT 1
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
 CHECK (jsonb_typeof(contents)='array')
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
 subtitle text NOT NULL DEFAULT ''
);
