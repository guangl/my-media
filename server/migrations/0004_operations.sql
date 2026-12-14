ALTER TABLE mymedia.settings ADD COLUMN scan_limit integer NOT NULL DEFAULT 1 CHECK (scan_limit BETWEEN 1 AND 4);
ALTER TABLE mymedia.library
 ADD COLUMN cron text NOT NULL DEFAULT '',
 ADD COLUMN next_scan timestamptz,
 ADD COLUMN naming text NOT NULL DEFAULT '{title}',
 ADD COLUMN idle_only boolean NOT NULL DEFAULT false,
 ADD COLUMN unavailable text[] NOT NULL DEFAULT '{}';
ALTER TABLE mymedia.scan
 ADD COLUMN depends_on uuid REFERENCES mymedia.scan(id),
 ADD COLUMN trigger_kind text NOT NULL DEFAULT 'initial',
 ADD COLUMN completed_roots integer NOT NULL DEFAULT 0,
 ADD COLUMN checkpoint_files integer NOT NULL DEFAULT 0,
 ADD COLUMN speed double precision NOT NULL DEFAULT 0,
 ADD COLUMN expected integer NOT NULL DEFAULT 0;
CREATE INDEX scan_by_library ON mymedia.scan(library_id,created_at DESC);
CREATE TABLE mymedia.services (
 provider text PRIMARY KEY, endpoint text NOT NULL, username text NOT NULL, secret text NOT NULL
);
UPDATE mymedia.schema_version SET version=4 WHERE singleton;
