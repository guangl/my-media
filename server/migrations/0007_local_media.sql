ALTER TABLE mymedia.library DROP CONSTRAINT library_kind_check,
 ADD CONSTRAINT library_kind_check CHECK (kind IN ('movie','series','anime','documentary','music','novel','comic'));
-- A physical file can own multiple tracks, chapters or pages. Keep the index
-- separate from user-editable metadata and replace it atomically on rescan.
ALTER TABLE mymedia.catalog ADD COLUMN contents jsonb NOT NULL DEFAULT '[]'
 CHECK (jsonb_typeof(contents)='array');
UPDATE mymedia.schema_version SET version=7 WHERE singleton;
