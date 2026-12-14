CREATE TABLE mymedia.settings (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 server_name text NOT NULL,
 cache_gib integer NOT NULL CHECK (cache_gib BETWEEN 1 AND 65536)
);
CREATE TABLE mymedia.library (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
 name text UNIQUE NOT NULL,
 kind text NOT NULL CHECK(kind IN ('movie','series','anime','documentary')),
 language text NOT NULL,
 roots text[] NOT NULL CHECK(cardinality(roots) BETWEEN 1 AND 32),
 created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE mymedia.media (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), library_id uuid NOT NULL REFERENCES mymedia.library);
CREATE TABLE mymedia.edition (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), media_id uuid NOT NULL REFERENCES mymedia.media);
CREATE TABLE mymedia.media_file (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), edition_id uuid NOT NULL REFERENCES mymedia.edition, path text UNIQUE NOT NULL);
CREATE TABLE mymedia.play_session (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), file_id uuid NOT NULL REFERENCES mymedia.media_file, started_at timestamptz NOT NULL DEFAULT now());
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
 updated timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX active_scan ON mymedia.scan(library_id) WHERE status IN ('queued','running','paused');
CREATE INDEX scan_ready ON mymedia.scan(priority DESC,created_at) WHERE status IN ('queued','running');
CREATE INDEX scan_recent ON mymedia.scan(updated DESC, id);
