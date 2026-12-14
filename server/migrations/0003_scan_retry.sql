ALTER TABLE mymedia.scan
    ADD COLUMN retry_at timestamptz,
    ADD COLUMN retries integer NOT NULL DEFAULT 0 CHECK (retries >= 0);
UPDATE mymedia.schema_version SET version=3 WHERE singleton;
