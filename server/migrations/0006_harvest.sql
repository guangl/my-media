CREATE TABLE mymedia.harvest (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
 batch uuid NOT NULL,
 library uuid NOT NULL REFERENCES mymedia.library(id),
 request jsonb NOT NULL,
 status text NOT NULL DEFAULT 'queued' CHECK(status IN ('queued','running','review','done','failed','paused','cancelled')),
 output text NOT NULL DEFAULT '',before_pause text, candidates jsonb NOT NULL DEFAULT '[]', note text NOT NULL DEFAULT '',
 record jsonb, claim uuid, due timestamptz NOT NULL DEFAULT now(), failures integer NOT NULL DEFAULT 0,
 created timestamptz NOT NULL DEFAULT now(), finished timestamptz, applied timestamptz
);
CREATE INDEX harvest_due ON mymedia.harvest(due) WHERE status IN ('queued','running');
CREATE INDEX harvest_export ON mymedia.harvest(due) WHERE output='pending';
CREATE INDEX harvest_match ON mymedia.harvest(library,(request->>'query'),created DESC)
 WHERE status='done' AND request->>'confirmed'='true';
CREATE INDEX harvest_library ON mymedia.harvest(library,created DESC,id);
CREATE INDEX harvest_batch ON mymedia.harvest(batch);
CREATE INDEX harvest_finish ON mymedia.harvest(finished DESC) WHERE finished IS NOT NULL;
CREATE OR REPLACE FUNCTION mymedia.work_ready(category text) RETURNS boolean LANGUAGE sql STABLE AS $$
 SELECT slots>0 AND (category<>'file' OR slots>(SELECT count(*) FROM mymedia.file_plan WHERE status='running'))
 AND (cooldown=0 OR coalesce(
   CASE category
    WHEN 'metadata' THEN greatest((SELECT max(refreshed_at) FROM mymedia.catalog),(SELECT max(finished) FROM mymedia.harvest))
    WHEN 'subtitle' THEN (SELECT max(updated) FROM mymedia.subtitle_job WHERE status IN ('failed','done'))
    WHEN 'segment' THEN (SELECT max(updated) FROM mymedia.segment_analysis WHERE status IN ('failed','done'))
    WHEN 'deep' THEN (SELECT max(updated) FROM mymedia.deep_check WHERE status IN ('failed','done'))
    WHEN 'file' THEN (SELECT max(updated) FROM mymedia.file_plan WHERE status NOT IN ('running','preview'))
   END <= now()-make_interval(secs=>cooldown),true))
 FROM mymedia.work_limit WHERE kind=category
$$;

CREATE OR REPLACE FUNCTION mymedia.work_claim(category text, playing boolean) RETURNS boolean LANGUAGE plpgsql AS $$
DECLARE capacity integer; active integer; checks integer; analyses integer;
BEGIN
    IF NOT pg_try_advisory_xact_lock(CASE WHEN category='metadata' THEN 484917307 WHEN category='subtitle' THEN 484917306 ELSE 484917305 END)
       THEN RETURN false; END IF;
    SELECT CASE WHEN playing AND idle THEN 0 WHEN playing THEN least(1,slots) ELSE slots END
    INTO capacity FROM mymedia.work_limit WHERE kind=category;
    IF capacity IS NULL OR capacity=0 OR NOT mymedia.work_ready(category) THEN RETURN false; END IF;
    IF category='metadata' THEN
        SELECT count(*) INTO active FROM mymedia.catalog WHERE claim IS NOT NULL AND claimed_until>=now();
        active := active + (SELECT count(*) FROM mymedia.harvest WHERE claim IS NOT NULL AND due>=now());
        RETURN active<capacity;
    END IF;
    IF category='subtitle' THEN
        SELECT count(*) INTO active FROM mymedia.subtitle_job WHERE status='running' AND updated>=now()-interval '1 minute';
        RETURN active<capacity;
    END IF;
    SELECT count(*) INTO checks FROM mymedia.deep_check WHERE status='running' AND updated>=now()-interval '1 minute';
    SELECT count(*) INTO analyses FROM mymedia.segment_analysis WHERE status='running' AND updated>=now()-interval '1 minute';
    RETURN (CASE WHEN category='deep' THEN checks ELSE analyses END)<capacity
       AND checks+analyses<(SELECT CASE WHEN playing THEN 1 ELSE max(slots) END
                           FROM mymedia.work_limit WHERE kind IN ('deep','segment'));
END $$;
