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
ALTER TABLE mymedia.resume ADD COLUMN dismissed timestamptz;
ALTER TABLE mymedia.catalog ADD COLUMN added_at timestamptz NOT NULL DEFAULT now(),
 ADD COLUMN changed_at timestamptz NOT NULL DEFAULT now();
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
UPDATE mymedia.schema_version SET version=9 WHERE singleton;
