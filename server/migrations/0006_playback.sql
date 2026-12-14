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
ALTER TABLE mymedia.play_session
 ADD COLUMN item_id uuid REFERENCES mymedia.catalog,
 ADD COLUMN watch_key text,
 ADD COLUMN device text NOT NULL DEFAULT '',
 ADD COLUMN duration float8 NOT NULL DEFAULT 0,
 ADD COLUMN position float8 NOT NULL DEFAULT 0,
 ADD COLUMN elapsed float8 NOT NULL DEFAULT 0,
 ADD COLUMN sequence bigint NOT NULL DEFAULT 0,
 ADD COLUMN watched boolean NOT NULL DEFAULT false,
 ADD COLUMN updated timestamptz NOT NULL DEFAULT now(),
 ADD COLUMN speed float8 NOT NULL DEFAULT 1,
 ADD COLUMN audio text NOT NULL DEFAULT '',
 ADD COLUMN subtitle text NOT NULL DEFAULT '',
 ADD COLUMN hidden boolean NOT NULL DEFAULT false;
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
UPDATE mymedia.schema_version SET version=6 WHERE singleton;
