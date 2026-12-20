-- The strongest theme match may differ from the two story references.
ALTER TABLE mymedia.segment_analysis ADD COLUMN neighbors jsonb;
ALTER TABLE mymedia.deep_schedule ADD COLUMN cpu_percent integer NOT NULL DEFAULT 100 CHECK (cpu_percent BETWEEN 1 AND 100);

-- Schedules only release already queued work. Never generate destructive file plans.
ALTER TABLE mymedia.work_limit
 ADD COLUMN cron text NOT NULL DEFAULT '',
 ADD COLUMN minutes integer NOT NULL DEFAULT 60 CHECK (minutes BETWEEN 1 AND 1440),
 ADD COLUMN due timestamptz,
 ADD COLUMN opened_until timestamptz;
CREATE FUNCTION mymedia.in_window(category text) RETURNS boolean LANGUAGE sql STABLE AS $$
 SELECT cron='' OR coalesce(opened_until>now(),false) FROM mymedia.work_limit WHERE kind=category
$$;

-- Estimate opaque network jobs using recent successful durations, without
-- updating work_limit (that would contend with configuration and job leases).
CREATE TABLE mymedia.job_duration(kind text PRIMARY KEY,seconds float8 NOT NULL);
CREATE FUNCTION mymedia.observe_duration() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE duration float8;
BEGIN
 IF TG_ARGV[0]='metadata' THEN
   duration:=extract(epoch FROM clock_timestamp()-OLD.claimed_until)+120;
 ELSE
   duration:=extract(epoch FROM clock_timestamp()-OLD.started);
 END IF;
 IF duration BETWEEN 0.01 AND 86400 THEN
   INSERT INTO mymedia.job_duration VALUES(TG_ARGV[0],duration)
   ON CONFLICT(kind) DO UPDATE SET seconds=0.8*mymedia.job_duration.seconds+0.2*excluded.seconds;
 END IF;
 RETURN NULL;
END $$;
CREATE TRIGGER metadata_duration AFTER UPDATE OF claim ON mymedia.catalog
 FOR EACH ROW WHEN (OLD.claim IS NOT NULL AND NEW.claim IS NULL AND NEW.refreshed_at IS DISTINCT FROM OLD.refreshed_at)
 EXECUTE FUNCTION mymedia.observe_duration('metadata');
CREATE TRIGGER subtitle_duration AFTER UPDATE OF status ON mymedia.subtitle_job
 FOR EACH ROW WHEN (OLD.status='running' AND NEW.status='done') EXECUTE FUNCTION mymedia.observe_duration('subtitle');

-- Record transitions regardless of whether scanning or periodic checks saw them first.
CREATE FUNCTION mymedia.log_root_state() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 INSERT INTO mymedia.event_log(category,subject,message,warning)
 SELECT 'scan',NEW.id,'媒体目录不可用，请检查挂载及读写权限 · '||path,true
 FROM unnest(NEW.unavailable) AS path WHERE NOT path=ANY(OLD.unavailable);
 INSERT INTO mymedia.event_log(category,subject,message,warning)
 SELECT 'scan',NEW.id,'媒体目录已恢复读写 · '||path,false
 FROM unnest(OLD.unavailable) AS path WHERE path=ANY(NEW.roots) AND NOT path=ANY(NEW.unavailable);
 RETURN NULL;
END $$;
CREATE TRIGGER root_state AFTER UPDATE OF unavailable ON mymedia.library
 FOR EACH ROW WHEN(NEW.unavailable IS DISTINCT FROM OLD.unavailable) EXECUTE FUNCTION mymedia.log_root_state();
