ALTER TABLE mymedia.library
 ADD COLUMN provider text NOT NULL DEFAULT 'local',
 ADD COLUMN rules jsonb NOT NULL DEFAULT '{}',
 ADD COLUMN dirty_at timestamptz,
 ADD COLUMN reconcile_at timestamptz NOT NULL DEFAULT now()+interval '6 hours',
 ADD COLUMN rules_version bigint NOT NULL DEFAULT 1;
ALTER TABLE mymedia.media_file DROP CONSTRAINT media_file_path_key;
CREATE INDEX file_path ON mymedia.media_file(path);
-- Excluded short clips have no catalog entry. Remember them across reconciliations.
CREATE TABLE mymedia.short_file (
 library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
 root text NOT NULL, path text NOT NULL, fingerprint text NOT NULL,
 PRIMARY KEY(library_id,path)
);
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
 UNIQUE(library_id,path)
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
UPDATE mymedia.schema_version SET version=5 WHERE singleton;
