-- Keep the automatic path key unchanged for every existing file.
ALTER TABLE mymedia.catalog ADD COLUMN manual_cut uuid;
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
UPDATE mymedia.schema_version SET version=13 WHERE singleton;
