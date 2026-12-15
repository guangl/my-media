-- Keep the last operation even after a favorite is removed.
CREATE TABLE mymedia.favorite_clock (
    kind text NOT NULL,
    identity text NOT NULL,
    operated_at timestamptz NOT NULL,
    PRIMARY KEY (kind, identity)
);
INSERT INTO mymedia.favorite_clock(kind, identity, operated_at)
SELECT kind, identity, added FROM mymedia.favorite;

-- Admission is serialized only during claims. Jobs run outside the lock.
ALTER TABLE mymedia.work_limit
    DROP CONSTRAINT work_limit_slots_check,
    ADD CHECK (slots BETWEEN 0 AND 4),
    ADD COLUMN idle boolean NOT NULL DEFAULT true,
    ADD COLUMN retries integer NOT NULL DEFAULT 0 CHECK (retries BETWEEN 0 AND 5),
    ADD COLUMN delay integer NOT NULL DEFAULT 60 CHECK (delay BETWEEN 5 AND 3600);
INSERT INTO mymedia.work_limit(kind,idle,retries,delay) VALUES ('metadata',false,3,900);
ALTER TABLE mymedia.catalog
    ADD COLUMN refresh_failures integer NOT NULL DEFAULT 0,
    ADD COLUMN refreshed_at timestamptz,
    ADD COLUMN refresh_priority integer NOT NULL DEFAULT 0,
    ADD COLUMN refresh_hold text CHECK (refresh_hold IN ('paused','cancelled'));
CREATE INDEX metadata_claimed ON mymedia.catalog(claimed_until) WHERE claim IS NOT NULL;
CREATE INDEX metadata_recent ON mymedia.catalog(refreshed_at DESC) WHERE refreshed_at IS NOT NULL;
-- A replacement or explicit new refresh supersedes a prior suspension.
CREATE FUNCTION mymedia.refresh_reset() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.fingerprint<>OLD.fingerprint OR
       (NEW.refresh_at IS NOT NULL AND NEW.refresh_at IS DISTINCT FROM OLD.refresh_at AND NEW.refreshed_at IS NOT DISTINCT FROM OLD.refreshed_at) THEN
        NEW.refresh_hold:=NULL;
        NEW.refresh_failures:=0;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER refresh_reset BEFORE UPDATE OF fingerprint,refresh_at ON mymedia.catalog
    FOR EACH ROW EXECUTE FUNCTION mymedia.refresh_reset();
CREATE VIEW mymedia.metadata_queue AS
    SELECT id AS item_id, refresh_priority AS priority,refresh_failures AS failures,
        md5(concat_ws(':',id,revision,claim,refresh_at,refresh_hold,refresh_priority))::uuid AS control,
        coalesce(refresh_hold, CASE WHEN claim IS NOT NULL THEN 'running'
          WHEN refresh_at<=now() THEN 'queued'
          WHEN refresh_failures>0 AND refresh_at IS NULL THEN 'failed'
          WHEN refresh_failures>0 THEN 'queued' ELSE 'done' END) AS status,
        coalesce(CASE WHEN claim IS NOT NULL THEN claimed_until-interval '2 minutes' END,
                 CASE WHEN refresh_at<=now() THEN refresh_at END,refreshed_at,changed_at) AS updated,
        CASE WHEN claim IS NOT NULL THEN claimed_until-interval '2 minutes' END AS started,
        CASE WHEN refresh_failures>0 THEN refresh_at END AS retry_at,note
    FROM mymedia.catalog WHERE NOT removed AND problem='' AND missing_since IS NULL
       AND (refresh_at<=now() OR refresh_hold IS NOT NULL OR refreshed_at IS NOT NULL);
DROP INDEX mymedia.deep_single;
ALTER TABLE mymedia.subtitle_job DROP CONSTRAINT subtitle_job_status_check;
ALTER TABLE mymedia.segment_analysis DROP CONSTRAINT segment_analysis_status_check;
CREATE FUNCTION mymedia.work_transition() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE policy mymedia.work_limit%ROWTYPE;
BEGIN
    IF NEW.status IS DISTINCT FROM OLD.status OR NEW.lease IS DISTINCT FROM OLD.lease
       OR NEW.priority IS DISTINCT FROM OLD.priority THEN
        NEW.control := gen_random_uuid();
    END IF;
    IF NEW.status = 'running' AND NEW.lease IS DISTINCT FROM OLD.lease THEN
        NEW.started := now();
        NEW.progress := 0;
        NEW.retry_at := NULL;
    ELSIF NEW.status = 'failed' AND OLD.status = 'running' THEN
        SELECT * INTO policy FROM mymedia.work_limit WHERE kind=TG_ARGV[0];
        IF NEW.failures < policy.retries THEN
            NEW.failures := NEW.failures + 1;
            NEW.status := 'queued';
            NEW.retry_at := now()+make_interval(secs=>policy.delay);
        END IF;
    ELSIF NEW.status = 'queued' AND OLD.status NOT IN ('paused','running','queued') THEN
        NEW.failures := 0;
        NEW.retry_at := NULL;
        NEW.control := gen_random_uuid();
    END IF;
    RETURN NEW;
END $$;
DO $$
DECLARE job record;
BEGIN
    FOR job IN SELECT * FROM (VALUES ('subtitle_job','subtitle'),('segment_analysis','segment'),('deep_check','deep')) AS j(tbl,kind)
    LOOP
        EXECUTE format('ALTER TABLE mymedia.%I
            ADD CHECK(status IN (''queued'',''running'',''paused'',''cancelled'',''done'',''failed'')),
            ADD COLUMN priority integer NOT NULL DEFAULT 0 CHECK(priority BETWEEN -10 AND 10),
            ADD COLUMN control uuid NOT NULL DEFAULT gen_random_uuid(),
            ADD COLUMN started timestamptz,
            ADD COLUMN progress double precision NOT NULL DEFAULT 0,
            ADD COLUMN retry_at timestamptz,
            ADD COLUMN failures integer NOT NULL DEFAULT 0', job.tbl);
        EXECUTE format('CREATE TRIGGER work_transition BEFORE UPDATE ON mymedia.%I
            FOR EACH ROW EXECUTE FUNCTION mymedia.work_transition(%L)',job.tbl,job.kind);
    END LOOP;
END $$;

CREATE OR REPLACE FUNCTION mymedia.work_ready(category text) RETURNS boolean LANGUAGE sql STABLE AS $$
 SELECT slots>0 AND (category<>'file' OR slots>(SELECT count(*) FROM mymedia.file_plan WHERE status='running'))
 AND (cooldown=0 OR coalesce(
   CASE category
    WHEN 'metadata' THEN (SELECT max(refreshed_at) FROM mymedia.catalog)
    WHEN 'subtitle' THEN (SELECT max(updated) FROM mymedia.subtitle_job WHERE status IN ('failed','done'))
    WHEN 'segment' THEN (SELECT max(updated) FROM mymedia.segment_analysis WHERE status IN ('failed','done'))
    WHEN 'deep' THEN (SELECT max(updated) FROM mymedia.deep_check WHERE status IN ('failed','done'))
    WHEN 'file' THEN (SELECT max(updated) FROM mymedia.file_plan WHERE status NOT IN ('running','preview'))
   END <= now()-make_interval(secs=>cooldown),true))
 FROM mymedia.work_limit WHERE kind=category
$$;

CREATE FUNCTION mymedia.work_claim(category text, playing boolean) RETURNS boolean LANGUAGE plpgsql AS $$
DECLARE capacity integer; active integer; checks integer; analyses integer;
BEGIN
    IF NOT pg_try_advisory_xact_lock(CASE WHEN category='metadata' THEN 484917307 WHEN category='subtitle' THEN 484917306 ELSE 484917305 END)
       THEN RETURN false; END IF;
    SELECT CASE WHEN playing AND idle THEN 0 WHEN playing THEN least(1,slots) ELSE slots END
    INTO capacity FROM mymedia.work_limit WHERE kind=category;
    IF capacity IS NULL OR capacity=0 OR NOT mymedia.work_ready(category) THEN RETURN false; END IF;
    IF category='metadata' THEN
        SELECT count(*) INTO active FROM mymedia.catalog WHERE claim IS NOT NULL AND claimed_until>=now();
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
