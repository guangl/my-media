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
UPDATE mymedia.schema_version SET version=15 WHERE singleton;
