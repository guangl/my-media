-- Frozen upgrade path for installed versions 1..31 only.
-- Each marker starts one step. The server runs only the missing suffix in
-- its setup transaction and records each target in the existing audit log.
-- For new installations and future changes use the top-level migrations.

-- upgrade to 2
-- favorite clock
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

-- upgrade to 3
-- activity log
-- Persist transitions, not every progress tick. Keep messages within the event retention budget.
CREATE FUNCTION mymedia.capture_background_event() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
  label text := NEW.status;
  issue boolean := NEW.status='failed';
BEGIN
  IF TG_OP='UPDATE' AND OLD.status=NEW.status AND
     (TG_TABLE_NAME<>'subtitle_job' OR
      (to_jsonb(NEW)->>'stage',to_jsonb(NEW)->>'detail') IS NOT DISTINCT FROM
      (to_jsonb(OLD)->>'stage',to_jsonb(OLD)->>'detail')) THEN
    RETURN NULL;
  END IF;
  IF TG_TABLE_NAME='subtitle_job' THEN
    label := concat_ws(' ',label,nullif(NEW.stage,''),nullif(NEW.detail,''));
  ELSIF TG_TABLE_NAME='deep_check' AND NEW.status='done' THEN
    issue := jsonb_array_length(NEW.findings)>0;
    label := label||' '||jsonb_array_length(NEW.findings)||' 项异常';
  END IF;
  INSERT INTO mymedia.event_log(category,subject,message,warning)
    VALUES(TG_ARGV[0],NEW.item_id,left(label,2048),issue);
  RETURN NULL;
END $$;
CREATE TRIGGER log_subtitle AFTER INSERT OR UPDATE OF status,stage,detail ON mymedia.subtitle_job
  FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('subtitle');
CREATE TRIGGER log_deep AFTER INSERT OR UPDATE OF status ON mymedia.deep_check
  FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('deep');
CREATE TRIGGER log_segment AFTER INSERT OR UPDATE OF status ON mymedia.segment_analysis
  FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('segment');

-- upgrade to 4
-- review
ALTER TABLE mymedia.file_digest ADD COLUMN allocated bigint;
CREATE TABLE mymedia.duplicate_ignore (
 library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
 series text NOT NULL, year text NOT NULL,
 PRIMARY KEY(library_id,series,year)
);
CREATE TABLE mymedia.media_sample (
 item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
 fingerprint text NOT NULL, duration double precision NOT NULL,
 signature jsonb NOT NULL, peers jsonb NOT NULL
);
CREATE INDEX sample_duration ON mymedia.media_sample(library_id,duration);
CREATE TABLE mymedia.bangumi_relations (
 subject text PRIMARY KEY, entries jsonb NOT NULL, updated timestamptz NOT NULL DEFAULT now()
);
CREATE VIEW mymedia.related_anime AS
 SELECT b.subject, r.id, r.title, r.relation
 FROM mymedia.bangumi_relations b
 CROSS JOIN LATERAL jsonb_to_recordset(b.entries) r(id text,title text,relation text);
CREATE INDEX catalog_bangumi ON mymedia.catalog(external_id)
 WHERE provider='bangumi' AND NOT removed;

-- upgrade to 5
-- review limits
ALTER TABLE mymedia.deep_schedule ADD COLUMN mib_per_second integer NOT NULL DEFAULT 0
 CHECK (mib_per_second BETWEEN 0 AND 1024);

-- A season may have its own subject. Never infer it from a series-wide IMDb ID.
CREATE FUNCTION mymedia.subject_id(source text, external text, metadata jsonb)
RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT CASE WHEN source='bangumi' THEN nullif(external,'')
             ELSE nullif(metadata->>'bangumiId','') END
$$;
CREATE INDEX catalog_subject ON mymedia.catalog(mymedia.subject_id(provider,external_id,fields))
 WHERE NOT removed AND mymedia.subject_id(provider,external_id,fields) IS NOT NULL;
CREATE VIEW mymedia.anime_links AS
 SELECT DISTINCT ON (subject,id) subject,id,relation FROM (
 SELECT subject,id,relation,0 AS priority FROM mymedia.related_anime
 UNION ALL
 SELECT id,subject,CASE relation WHEN '前传' THEN '续作' WHEN '续作' THEN '前传' ELSE '关联作品' END,1
 FROM mymedia.related_anime
 ) links ORDER BY subject,id,priority;
ALTER TABLE mymedia.deep_schedule ADD COLUMN cron text NOT NULL DEFAULT '';

-- upgrade to 6
-- harvest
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

-- upgrade to 7
-- catalog read
CREATE INDEX IF NOT EXISTS catalog_work_identity ON mymedia.catalog (library_id,(coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),mymedia.work_key(library_id,series,year,id)))) WHERE NOT removed;

-- Keep large JSON, file paths and regular expressions out of repeated library reads.
CREATE VIEW mymedia.catalog_card_source AS
SELECT id,library_id,series,year,season,episode,provider,external_id,
       coalesce(nullif(series,''),path) AS name,
       coalesce(nullif(fields->>'title',''),nullif(series,''),'') AS title,
       substring(path from '(?i)\[tmdbid=([0-9]+)\]') AS tag,
       coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
                mymedia.work_key(library_id,series,year,id)) AS identity,
       mymedia.subject_id(provider,external_id,fields) AS subject,
       coalesce(fields->>'groupId','') AS mapping,
       thumbnail,root,missing_since,held,problem<>'' AS broken,
       claim IS NOT NULL AS active,refresh_at
FROM mymedia.catalog WHERE NOT removed;

LOCK TABLE mymedia.catalog IN SHARE ROW EXCLUSIVE MODE;
CREATE TABLE mymedia.catalog_card AS SELECT * FROM mymedia.catalog_card_source;
ALTER TABLE mymedia.catalog_card ADD PRIMARY KEY(id);
CREATE INDEX card_library ON mymedia.catalog_card(library_id);
CREATE INDEX card_subject ON mymedia.catalog_card(subject) WHERE subject IS NOT NULL;
CREATE FUNCTION mymedia.sync_catalog_card() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        DELETE FROM mymedia.catalog_card WHERE id=OLD.id;
    END IF;
    IF TG_OP <> 'DELETE' AND NOT NEW.removed THEN
        INSERT INTO mymedia.catalog_card SELECT * FROM mymedia.catalog_card_source WHERE id=NEW.id;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER sync_catalog_card AFTER INSERT OR DELETE OR UPDATE OF
    library_id,series,year,season,episode,provider,external_id,fields,path,thumbnail,root,
    missing_since,held,problem,claim,refresh_at,removed
ON mymedia.catalog FOR EACH ROW EXECUTE FUNCTION mymedia.sync_catalog_card();

CREATE OR REPLACE VIEW mymedia.episode_inventory AS
WITH sources AS (
    SELECT DISTINCT c.library_id,c.series,c.year,c.provider,c.external_id,l.language,
      CASE WHEN c.provider='bangumi' THEN c.season ELSE c.mapping END mapping
    FROM mymedia.catalog_card c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.series<>'' AND c.episode<>'' AND c.external_id<>''
), planned AS (
    SELECT s.library_id,s.series,s.year,e.*,g.updated
    FROM sources s JOIN mymedia.guide g USING(provider,external_id,language,mapping)
    CROSS JOIN LATERAL jsonb_to_recordset(g.entries)
       e(season int,episode int,air date,title text,summary text)
    UNION ALL
    SELECT library_id,series,year,season,episode,NULL,'','',NULL
    FROM mymedia.episode_override WHERE action='expected'
), episodes AS (
    SELECT DISTINCT ON (library_id,series,year,season,episode) * FROM planned
    ORDER BY library_id,series,year,season,episode,updated DESC NULLS LAST,title
), local AS (
    SELECT library_id,series,year,season::int,episode::int,count(*) versions
    FROM mymedia.catalog_card WHERE missing_since IS NULL AND NOT held
      AND season ~ '^[0-9]{1,5}$' AND episode ~ '^[0-9]{1,5}$'
    GROUP BY 1,2,3,4,5
)
SELECT e.*,coalesce(l.versions,0) versions,o.action,
    w.action IS NOT NULL AS work_ignore, s.action IS NOT NULL AS season_ignore,
    CASE WHEN w.action IS NOT NULL OR s.action IS NOT NULL OR o.action='ignore' THEN 'ignored'
         WHEN l.versions>0 OR o.action='present' THEN 'present'
         WHEN o.action='expected' THEN 'missing'
         WHEN e.air IS NULL THEN 'unknown'
         WHEN e.air>(now() AT TIME ZONE 'Asia/Shanghai')::date THEN 'upcoming'
         ELSE 'missing' END AS state
FROM episodes e LEFT JOIN local l USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override o USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override w ON (w.library_id,w.series,w.year,w.season,w.episode)=(e.library_id,e.series,e.year,-1,0)
LEFT JOIN mymedia.episode_override s ON (s.library_id,s.series,s.year,s.season,s.episode)=(e.library_id,e.series,e.year,e.season,0);

-- upgrade to 8
-- skip defaults
ALTER TABLE mymedia.settings
  ADD COLUMN opening text NOT NULL DEFAULT 'first' CHECK (opening IN ('off','manual','auto','first')),
  ADD COLUMN ending text NOT NULL DEFAULT 'first' CHECK (ending IN ('off','manual','auto','first'));

-- upgrade to 9
-- caption review
-- Version zero only recorded possible Han characters, without a verdict.
ALTER TABLE mymedia.subtitle_job ADD COLUMN review_version smallint NOT NULL DEFAULT 0;

-- upgrade to 10
-- anime mapping
-- open-ani/bangumi-tmdb (CC BY 4.0). Never replace local identifications on sync.
CREATE TABLE mymedia.anime_mapping_release (
    singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
    revision text NOT NULL, generated_at timestamptz NOT NULL,
    synced_at timestamptz NOT NULL DEFAULT now(),
    subjects integer NOT NULL CHECK(subjects>0), episodes integer NOT NULL CHECK(episodes>0)
);
CREATE TABLE mymedia.anime_subject (
    bangumi integer PRIMARY KEY CHECK(bangumi>0),
    targets jsonb NOT NULL CHECK(jsonb_array_length(targets)>0)
);
CREATE TABLE mymedia.anime_episode (
    bangumi_episode integer PRIMARY KEY CHECK(bangumi_episode>0),
    bangumi integer NOT NULL REFERENCES mymedia.anime_subject,
    targets jsonb NOT NULL CHECK(jsonb_array_length(targets)>0)
);
CREATE INDEX anime_episode_subject ON mymedia.anime_episode(bangumi);
CREATE INDEX anime_episode_tmdb ON mymedia.anime_episode
    (((targets->0->>'id')::integer),((targets->0->>'season')::integer),((targets->0->>'episode')::integer))
    WHERE targets->0->>'type'='tv' AND jsonb_array_length(targets)=1;
CREATE TABLE mymedia.anime_identification (
    item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
    fingerprint text NOT NULL, bangumi_episode integer NOT NULL CHECK(bangumi_episode>0),
    air date NOT NULL
);

-- upgrade to 11
-- maintenance
CREATE TABLE mymedia.maintenance (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
 ordered boolean NOT NULL DEFAULT false,
 sync_due timestamptz NOT NULL DEFAULT now(),
 ratings_due timestamptz NOT NULL DEFAULT now()
);
INSERT INTO mymedia.maintenance DEFAULT VALUES;
CREATE TABLE mymedia.sync_log (
 id bigserial PRIMARY KEY, created timestamptz NOT NULL DEFAULT now(),
 source text NOT NULL, result text NOT NULL, revision text
);
CREATE TABLE mymedia.organize_rule (
 library_id uuid PRIMARY KEY REFERENCES mymedia.library ON DELETE CASCADE,
 source text NOT NULL, target text NOT NULL CHECK(target<>source),
 action text NOT NULL CHECK(action IN ('copy','link')), since timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE mymedia.organize_attempt (
 item_id uuid REFERENCES mymedia.catalog ON DELETE CASCADE, fingerprint text,
 updated timestamptz NOT NULL DEFAULT now(), result text NOT NULL, PRIMARY KEY(item_id,fingerprint)
);

CREATE FUNCTION mymedia.dependencies_ready(item uuid, task text) RETURNS boolean LANGUAGE sql STABLE AS $$
 SELECT NOT ordered OR (
 NOT EXISTS(SELECT FROM mymedia.metadata_queue WHERE item_id=item AND status IN ('running','queued','paused','failed'))
 AND (task='subtitle' OR NOT EXISTS(SELECT FROM mymedia.subtitle_job WHERE item_id=item AND status IN ('running','queued','paused','failed')))
 AND (task<>'deep' OR NOT EXISTS(SELECT FROM mymedia.segment_analysis WHERE item_id=item AND status IN ('running','queued','paused','failed'))))
 FROM mymedia.maintenance
$$;

CREATE TABLE mymedia.notice (
 id bigserial PRIMARY KEY, created timestamptz NOT NULL DEFAULT now(),
 category text NOT NULL, library text NOT NULL, reason text NOT NULL,
 attempts int NOT NULL DEFAULT 0, due timestamptz DEFAULT now(),
 status text NOT NULL DEFAULT '等待', error text NOT NULL DEFAULT ''
);
CREATE INDEX notice_due ON mymedia.notice(due) WHERE due IS NOT NULL;
CREATE FUNCTION mymedia.queue_notice() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE lib text; event text; msg text;
BEGIN
 IF TG_TABLE_NAME='scan' THEN
   SELECT name,CASE WHEN NEW.status='failed' THEN '扫描失败，详情见扫描任务'
    WHEN cardinality(unavailable)>0 THEN '已跳过离线目录，已扫描 '||NEW.files||' 个文件'
    ELSE '扫描完成，共 '||NEW.files||' 个文件' END INTO lib,msg FROM mymedia.library WHERE id=NEW.library_id;
   event:=CASE WHEN NEW.status='failed' THEN '扫描失败' WHEN msg LIKE '已跳过%' THEN '部分扫描' ELSE '扫描完成' END;
 ELSIF TG_TABLE_NAME='catalog' THEN
   SELECT name INTO lib FROM mymedia.library WHERE id=NEW.library_id;
   event:=CASE WHEN NEW.note='未找到唯一匹配' THEN '未匹配' WHEN NEW.note LIKE '%映射%' THEN '映射冲突' ELSE '元数据采集失败' END;
   msg:=left(split_part(NEW.note,'，次日',1),240);
 ELSE
   SELECT l.name INTO lib FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id WHERE c.id=NEW.item_id;
   event:=CASE WHEN TG_TABLE_NAME='subtitle_job' THEN '字幕处理失败' ELSE '深度检查异常' END;
   msg:=CASE WHEN NEW.status='failed' THEN '任务执行失败' ELSE '发现异常，请查看深度检查记录' END;
 END IF;
 IF lib IS NOT NULL THEN
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES(event,lib,msg,now()+CASE WHEN TG_TABLE_NAME='scan' THEN interval '0' ELSE interval '15 seconds' END);
 END IF;
 RETURN NULL;
END $$;
CREATE TRIGGER scan_notice AFTER UPDATE OF status ON mymedia.scan FOR EACH ROW
 WHEN (OLD.status<>NEW.status AND NEW.status IN ('completed','failed')) EXECUTE FUNCTION mymedia.queue_notice();
CREATE TRIGGER metadata_notice AFTER UPDATE OF refreshed_at ON mymedia.catalog FOR EACH ROW
 WHEN (NEW.refreshed_at IS DISTINCT FROM OLD.refreshed_at AND
 ((NEW.refresh_failures>0 AND (OLD.refresh_failures=0 OR OLD.note LIKE '采集失败，%'))
 OR ((NEW.note='未找到唯一匹配' OR NEW.note LIKE '已采集%映射%') AND OLD.note IS DISTINCT FROM NEW.note))) EXECUTE FUNCTION mymedia.queue_notice();
CREATE TRIGGER subtitle_notice AFTER UPDATE OF status ON mymedia.subtitle_job FOR EACH ROW
 WHEN (OLD.status<>NEW.status AND NEW.status='failed') EXECUTE FUNCTION mymedia.queue_notice();
CREATE TRIGGER deep_notice AFTER UPDATE OF status ON mymedia.deep_check FOR EACH ROW
 WHEN (OLD.status<>NEW.status AND (NEW.status='failed' OR (NEW.status='done' AND jsonb_array_length(NEW.findings)>0))) EXECUTE FUNCTION mymedia.queue_notice();

ALTER TABLE mymedia.anime_identification ADD COLUMN verified_target jsonb,
 ALTER COLUMN bangumi_episode DROP NOT NULL,
 ADD CONSTRAINT has_identity CHECK (bangumi_episode IS NOT NULL OR verified_target IS NOT NULL);
CREATE VIEW mymedia.metadata_quality AS
WITH items AS (
 SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,
 c.fields->>'episodeAirDate' air,c.fields->>'episodeTitle' title,c.fields->>'episodeSummary' summary,
 c.fields->>'still' still,i.bangumi_episode,i.air::text expected,e.targets,i.verified_target,c.note,
 substring(c.path from '(?i)\[tmdbid=([0-9]+)\]') tag,c.library_id
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.anime_episode e ON e.bangumi_episode=i.bangumi_episode
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('anime','tv','series') AND c.episode<>'' AND c.season<>''
), checked AS (
 SELECT id,series,season,episode,revision,bangumi_episode,targets,concat_ws('、',
 CASE WHEN note LIKE '%映射%' OR bangumi_episode IS NOT NULL AND ((verified_target IS NOT NULL AND targets->0 IS DISTINCT FROM verified_target) OR targets IS NULL OR jsonb_array_length(targets)<>1 OR targets->0->>'type'<>'tv' OR targets->0->>'id' IS DISTINCT FROM tag) THEN '映射冲突' END,
 CASE WHEN expected IS NOT NULL AND expected IS DISTINCT FROM air THEN '日期不符' END,
 CASE WHEN coalesce(air,'')='' THEN '缺播出日期' END,
 CASE WHEN coalesce(title,'')='' THEN '缺标题' END,
 CASE WHEN coalesce(summary,'')='' THEN '缺简介' END,
 CASE WHEN coalesce(still,'')='' THEN '缺剧照' END,
 CASE WHEN language LIKE 'zh%' AND (concat(title,summary) ~ '[ぁ-ゖ가-힣]' OR concat(title,summary) ~ '[ァ-ヺｦ-ﾟ]{4}') THEN '非中文' END,
 CASE WHEN title<>'' AND air<>'' AND min(season) OVER w<>max(season) OVER w THEN '跨季重复' END) issues
 FROM items WINDOW w AS (PARTITION BY library_id,series,provider,external_id,air,title)
)
SELECT * FROM checked WHERE issues<>'';

CREATE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce(mapped.t->>'season',season) season,coalesce(mapped.t->>'episode',episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified_target,e.targets->0) t FROM mymedia.anime_identification i LEFT JOIN mymedia.anime_episode e USING(bangumi_episode)
        JOIN mymedia.catalog c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND i.verified_target->>'id'=card.external_id) OR (jsonb_array_length(e.targets)=1
        AND e.targets->0->>'type'='tv' AND e.targets->0->>'id'=card.external_id AND (i.verified_target IS NULL OR i.verified_target=e.targets->0))) AND card.tag=card.external_id AND c.fields->>'episodeAirDate'=i.air::text
      ) mapped ON true;
CREATE OR REPLACE VIEW mymedia.episode_inventory AS
WITH sources AS (
    SELECT DISTINCT c.library_id,c.series,c.year,c.provider,c.external_id,l.language,
      CASE WHEN c.provider='bangumi' THEN c.season ELSE c.mapping END mapping
    FROM mymedia.catalog_card c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.series<>'' AND c.episode<>'' AND c.external_id<>''
), planned AS (
    SELECT s.library_id,s.series,s.year,e.*,g.updated
    FROM sources s JOIN mymedia.guide g USING(provider,external_id,language,mapping)
    CROSS JOIN LATERAL jsonb_to_recordset(g.entries)
       e(season int,episode int,air date,title text,summary text)
    UNION ALL
    SELECT library_id,series,year,season,episode,NULL,'','',NULL
    FROM mymedia.episode_override WHERE action='expected'
), episodes AS (
    SELECT DISTINCT ON (library_id,series,year,season,episode) * FROM planned
    ORDER BY library_id,series,year,season,episode,updated DESC NULLS LAST,title
), local AS (
    SELECT library_id,series,year,season::int,episode::int,count(*) versions
    FROM mymedia.inventory_card WHERE missing_since IS NULL AND NOT held
      AND season ~ '^[0-9]{1,5}$' AND episode ~ '^[0-9]{1,5}$'
    GROUP BY 1,2,3,4,5
)
SELECT e.*,coalesce(l.versions,0) versions,o.action,
    w.action IS NOT NULL AS work_ignore, s.action IS NOT NULL AS season_ignore,
    CASE WHEN w.action IS NOT NULL OR s.action IS NOT NULL OR o.action='ignore' THEN 'ignored'
         WHEN l.versions>0 OR o.action='present' THEN 'present'
         WHEN o.action='expected' THEN 'missing'
         WHEN e.air IS NULL THEN 'unknown'
         WHEN e.air>(now() AT TIME ZONE 'Asia/Shanghai')::date THEN 'upcoming'
         ELSE 'missing' END AS state
FROM episodes e LEFT JOIN local l USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override o USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override w ON (w.library_id,w.series,w.year,w.season,w.episode)=(e.library_id,e.series,e.year,-1,0)
LEFT JOIN mymedia.episode_override s ON (s.library_id,s.series,s.year,s.season,s.episode)=(e.library_id,e.series,e.year,e.season,0);

-- upgrade to 12
-- original episodes
-- Retain the raw findings for the one-off upgrade pass. Japanese is a valid
-- fallback after checking Chinese sources, not a reason to reject the episode.
ALTER VIEW mymedia.metadata_quality RENAME TO metadata_checks;
CREATE VIEW mymedia.metadata_quality AS
WITH classified AS (
 SELECT q.id,q.series,q.season,q.episode,q.revision,q.bangumi_episode,q.targets,
   CASE WHEN c.fields->>'_episodeFallback' IN ('zh','ja') AND l.kind='anime' AND l.language LIKE 'zh%'
        THEN array_to_string(array_remove(string_to_array(q.issues,'、'),'非中文'),'、')
        ELSE q.issues END AS issues
 FROM mymedia.metadata_checks q JOIN mymedia.catalog c ON c.id=q.id
 JOIN mymedia.library l ON l.id=c.library_id
)
SELECT * FROM classified WHERE issues<>'';

-- Existing eligible files enter the ordinary durable queue once. Never reset
-- an active lease, user hold, manual match, or manual field.
WITH review AS MATERIALIZED (
 SELECT id FROM mymedia.metadata_checks WHERE issues ~ '映射冲突|非中文|缺标题|缺简介|缺剧照'
)
UPDATE mymedia.catalog c SET refresh_at=now()
FROM review r,mymedia.library l
WHERE c.id=r.id AND l.id=c.library_id AND l.kind='anime' AND l.provider='auto'
 AND c.fields->>'_automatic'='true' AND coalesce(c.fields->>'groupId','')=''
 AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
 AND c.claim IS NULL AND c.refresh_hold IS NULL AND c.refresh_failures=0
 AND cardinality(c.locked)=0 AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
 AND (c.refresh_at IS NULL OR c.refresh_at>now());

-- upgrade to 13
-- playback cache
ALTER TABLE mymedia.settings
    ADD COLUMN playback_cache_mode text NOT NULL DEFAULT 'memory'
        CHECK (playback_cache_mode IN ('memory', 'disk', 'hybrid')),
    ADD COLUMN playback_cache_mib integer NOT NULL DEFAULT 128
        CHECK (playback_cache_mib BETWEEN 16 AND 2048);

-- upgrade to 14
-- read revision
-- Give each writer its own row so independent scans and progress reports
-- never wait on a shared cache counter. Changes become visible at commit.
CREATE TABLE mymedia.read_revision (
    writer integer PRIMARY KEY,
    revision bigint NOT NULL
);
CREATE FUNCTION mymedia.invalidate_reads() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF current_setting('mymedia.reads_dirty', true) IS DISTINCT FROM 'yes' THEN
        INSERT INTO mymedia.read_revision VALUES (pg_backend_pid(), txid_current())
        ON CONFLICT (writer) DO UPDATE SET revision = excluded.revision;
        PERFORM set_config('mymedia.reads_dirty', 'yes', true);
    END IF;
    RETURN NULL;
END $$;

DO $$
DECLARE relation text;
BEGIN
    FOREACH relation IN ARRAY ARRAY['catalog','library','guide','playlist','favorite','resume','play_session'] LOOP
        EXECUTE format('CREATE TRIGGER invalidate_reads AFTER INSERT OR UPDATE OR DELETE ON mymedia.%I
            FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads()',relation);
        EXECUTE format('CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.%I
            FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads()',relation);
    END LOOP;
END $$;

-- upgrade to 15
-- catalog reads
-- Keep malformed provider dates bounded. Valid dates have exactly ten characters.
CREATE INDEX catalog_air_day ON mymedia.catalog (left(coalesce(fields->>'episodeAirDate',''), 11))
WHERE NOT removed AND NOT held AND missing_since IS NULL AND episode<>'' AND problem='';

-- Match the work representative chosen by the added_desc grid.
CREATE INDEX catalog_work_added ON mymedia.catalog
(library_id, (coalesce(nullif(series,''),id::text)), year, added_at DESC, id)
INCLUDE (series) WHERE NOT removed;

-- Cover the homepage windows without reading the full metadata rows.
CREATE INDEX catalog_home_work ON mymedia.catalog
(library_id,series,year,(CASE WHEN series='' THEN id END),added_at DESC,id)
INCLUDE (season,episode) WHERE NOT removed;

-- upgrade to 16
-- background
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

-- upgrade to 17
-- playback defaults
ALTER TABLE mymedia.settings
  ADD COLUMN completion_mode text NOT NULL DEFAULT 'next'
    CHECK (completion_mode IN ('next','stop','exit','one','loop','shuffle')),
  ADD COLUMN subtitle_mode text NOT NULL DEFAULT 'zh' CHECK (subtitle_mode IN ('zh','off'));

-- upgrade to 18
-- subtitle notice
-- Keep names and provider output from private libraries out of external notifications.
CREATE FUNCTION mymedia.subtitle_failure_notice() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE lib text; film text; private_item boolean; msg text;
BEGIN
 SELECT l.name,regexp_replace(c.path,'^.*/',''),c.root LIKE '%/.private-video' OR c.provider='av'
 INTO lib,film,private_item FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE c.id=NEW.item_id;
 IF lib IS NULL THEN RETURN NULL; END IF;
 msg:=CASE WHEN private_item THEN '私密影片' ELSE left(regexp_replace(film,'[[:cntrl:]]',' ','g'),120) END
   ||E'\n'||coalesce(nullif(NEW.stage,''),'字幕处理')
   ||' · '||CASE WHEN private_item THEN '请在后台查看失败原因'
      ELSE coalesce(nullif(left(NEW.detail,240),''),'未返回错误信息') END;
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES('字幕处理失败',lib,msg,now()+interval '15 seconds');
 RETURN NULL;
END $$;
CREATE OR REPLACE TRIGGER subtitle_notice AFTER UPDATE OF status ON mymedia.subtitle_job FOR EACH ROW
 WHEN (OLD.status<>NEW.status AND NEW.status='failed') EXECUTE FUNCTION mymedia.subtitle_failure_notice();

-- upgrade to 19
-- playback budget
-- Adopt the new default for sessions still using the original memory policy.
ALTER TABLE mymedia.settings ALTER COLUMN playback_cache_mib SET DEFAULT 1024;
UPDATE mymedia.settings SET playback_cache_mib = 1024
WHERE playback_cache_mode = 'memory' AND playback_cache_mib = 128;

-- upgrade to 20
-- work memory
-- Resolve against live records so edits, removals and library changes invalidate aliases immediately.
CREATE FUNCTION mymedia.name_key(v text) RETURNS text LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT regexp_replace(lower(normalize(coalesce(v,''),NFKC)), '[[:space:]_.·-]+','','g')
$$;
CREATE FUNCTION mymedia.work_names(title text, f jsonb) RETURNS text[] LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT array_agg(DISTINCT mymedia.name_key(v)) FROM unnest(
   ARRAY[title,f->>'title',f->>'original',f->>'_releaseName',f->'_machineSource'->>'title']
   ||string_to_array(coalesce(f->>'aliases',''),'、')
   ||string_to_array(coalesce(f->>'_sourceAliases',''),'、')) v WHERE length(mymedia.name_key(v))>=2
$$;
CREATE INDEX catalog_names ON mymedia.catalog USING gin(mymedia.work_names(series,fields))
 WHERE NOT removed AND external_id<>'';

CREATE FUNCTION mymedia.remember_work(lib uuid, source text, name text, released text, s text, episodic boolean)
RETURNS jsonb LANGUAGE sql STABLE AS $$
 WITH hits AS (
 SELECT provider,external_id,series,year,season,fields,added_at,id
 FROM mymedia.catalog WHERE library_id=lib AND NOT removed AND external_id<>''
 AND provider IN ('tmdb','tvmaze','bangumi') AND source IN ('auto',provider)
 AND NOT held AND missing_since IS NULL AND problem='' AND root NOT LIKE '%/.private-video'
 AND (episode<>'')=episodic AND (released='' OR year=released OR (year='' AND left(fields->>'date',4)=released))
 AND (provider<>'bangumi' OR season=s)
 AND mymedia.work_names(series,fields) @> ARRAY[mymedia.name_key(name)]
 ), chosen AS (
 SELECT * FROM hits ORDER BY added_at,id LIMIT 1
 ), groups AS (
 SELECT min(fields->>'groupId') AS grp,count(DISTINCT fields->>'groupId') AS n FROM hits WHERE season=s
 )
 SELECT jsonb_strip_nulls(jsonb_build_object('series',series,'year',year,'provider',provider,'id',external_id,'group',nullif(grp,'')))
 FROM chosen,groups WHERE n<=1 AND (SELECT count(DISTINCT (provider,external_id)) FROM hits)=1
$$;

CREATE TABLE mymedia.anime_catalog (
 subject integer PRIMARY KEY CHECK(subject>0), title text NOT NULL, original text NOT NULL,
 platform text NOT NULL, premiere date, expected integer, episodes jsonb NOT NULL, sequels integer[] NOT NULL
);
CREATE INDEX anime_premiere ON mymedia.anime_catalog(premiere);
CREATE TABLE mymedia.anime_archive (
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton), revision text NOT NULL, synced_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX anime_sequel_links ON mymedia.anime_catalog USING gin(sequels);

CREATE VIEW mymedia.anime_quarters AS
 SELECT a.*,date_trunc('quarter',premiere::timestamp)::date quarter_start,
 jsonb_array_length(episodes) listed, m.targets
 FROM mymedia.anime_catalog a LEFT JOIN mymedia.anime_subject m ON m.bangumi=a.subject
 WHERE premiere IS NOT NULL;

-- An organized path need not contain a provider tag. Use the verified database identity.
CREATE OR REPLACE VIEW mymedia.metadata_checks AS
WITH items AS (
 SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,
 c.fields->>'episodeAirDate' air,c.fields->>'episodeTitle' title,c.fields->>'episodeSummary' summary,
 c.fields->>'still' still,i.bangumi_episode,i.air::text expected,e.targets,i.verified_target,c.note,
 coalesce(CASE WHEN c.provider='tmdb' THEN nullif(c.external_id,'') END,c.fields->>'_tmdbHint',substring(c.path from '(?i)\[tmdbid=([0-9]+)\]')) tag,c.library_id
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.anime_episode e ON e.bangumi_episode=i.bangumi_episode
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('anime','tv','series') AND c.episode<>'' AND c.season<>''
), checked AS (
 SELECT id,series,season,episode,revision,bangumi_episode,targets,concat_ws('、',
 CASE WHEN (note LIKE '%映射%' OR note='已采集，分集资料待自动复查') OR bangumi_episode IS NOT NULL AND ((verified_target IS NOT NULL AND targets->0 IS DISTINCT FROM verified_target) OR targets IS NULL OR jsonb_array_length(targets)<>1 OR targets->0->>'type'<>'tv' OR targets->0->>'id' IS DISTINCT FROM tag) THEN '映射冲突' END,
 CASE WHEN expected IS NOT NULL AND expected IS DISTINCT FROM air THEN '日期不符' END,
 CASE WHEN coalesce(air,'')='' THEN '缺播出日期' END,
 CASE WHEN coalesce(title,'')='' THEN '缺标题' END,
 CASE WHEN coalesce(summary,'')='' THEN '缺简介' END,
 CASE WHEN coalesce(still,'')='' THEN '缺剧照' END,
 CASE WHEN language LIKE 'zh%' AND (concat(title,summary) ~ '[ぁ-ゖ가-힣]' OR concat(title,summary) ~ '[ァ-ヺｦ-ﾟ]{4}') THEN '非中文' END,
 CASE WHEN title<>'' AND air<>'' AND min(season) OVER w<>max(season) OVER w THEN '跨季重复' END) issues
 FROM items WINDOW w AS (PARTITION BY library_id,series,provider,external_id,air,title)
)
SELECT * FROM checked WHERE issues<>'';

CREATE OR REPLACE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce(mapped.t->>'season',season) season,coalesce(mapped.t->>'episode',episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified_target,e.targets->0) t FROM mymedia.anime_identification i LEFT JOIN mymedia.anime_episode e USING(bangumi_episode)
        JOIN mymedia.catalog c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND i.verified_target->>'id'=card.external_id) OR (jsonb_array_length(e.targets)=1
        AND e.targets->0->>'type'='tv' AND e.targets->0->>'id'=card.external_id AND (i.verified_target IS NULL OR i.verified_target=e.targets->0))) AND coalesce(card.tag,c.fields->>'_tmdbHint',card.external_id)=card.external_id AND c.fields->>'episodeAirDate'=i.air::text
      ) mapped ON true;

-- upgrade to 21
-- annual episodes
CREATE FUNCTION mymedia.complete_episode(f jsonb) RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT coalesce(f->>'episodeTitle','') ~ '[^[:space:]]'
    AND coalesce(f->>'episodeSummary','') ~ '[^[:space:]]'
    AND coalesce(f->>'still','') ~ '[^[:space:]]'
$$;

-- Only move schedules generated by the previous defaults or the archive import.
-- Leave explicit requests, retries, suspensions and mapping corrections alone.
UPDATE mymedia.catalog c SET refresh_at=c.refreshed_at+interval '365 days'
FROM mymedia.library l
WHERE l.id=c.library_id AND NOT l.retired AND l.kind IN ('anime','series','documentary')
 AND coalesce((l.rules->>'refreshDays')::int,0)=0
 AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
 AND c.claim IS NULL AND c.refresh_hold IS NULL AND c.refresh_failures=0 AND NOT c.force_refresh
 AND c.episode<>'' AND mymedia.complete_episode(c.fields)
 AND c.note IN ('已采集','已采集，分集资料待补全','已采集 TMDB，等待补查 Bangumi','已应用采集结果')
 AND (c.refresh_at IN (c.refreshed_at+interval '1 day',c.refreshed_at+interval '7 days',c.refreshed_at+interval '30 days')
      OR c.refresh_at=(SELECT synced_at FROM mymedia.anime_archive));

-- Short-lived provider responses. Only the opaque request digest is stored.
CREATE TABLE mymedia.metadata_response (
 digest text PRIMARY KEY, payload text NOT NULL, expires timestamptz NOT NULL
);
CREATE INDEX metadata_response_expiry ON mymedia.metadata_response(expires);
CREATE INDEX catalog_translated_work ON mymedia.catalog(library_id,provider,external_id)
 WHERE NOT removed AND fields ? '_machineSource';

-- upgrade to 22
-- worker wakeups
-- A wake-up carries no data. Workers always re-read committed state, including
-- after reconnect. PostgreSQL coalesces identical signals in one transaction.
CREATE FUNCTION mymedia.wake_worker() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('mymedia_workers', TG_TABLE_NAME);
    RETURN NULL;
END
$$;

CREATE TRIGGER wake_index AFTER INSERT ON mymedia.outbox
    FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();
CREATE TRIGGER wake_delivery AFTER INSERT OR UPDATE OF due ON mymedia.notice
    FOR EACH ROW WHEN (NEW.due IS NOT NULL) EXECUTE FUNCTION mymedia.wake_worker();
CREATE TRIGGER wake_watcher AFTER INSERT OR DELETE OR UPDATE OF roots, rules, retired ON mymedia.library
    FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();

-- upgrade to 23
-- caption fill
-- Historical reviews and explicit frame checks never opt into translation.
ALTER TABLE mymedia.subtitle_job ADD COLUMN auto_fill boolean NOT NULL DEFAULT false;

-- upgrade to 24
-- subtitle language
-- A queued or completed job belongs to a specific library language. Keep
-- existing controls, leases and digests intact when adding the target.
ALTER TABLE mymedia.subtitle_job ADD COLUMN language text NOT NULL DEFAULT '';
UPDATE mymedia.subtitle_job j SET language=l.language
FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
WHERE j.item_id=c.id;

-- Only Chinese targets can be satisfied by the legacy Chinese frame review.
CREATE FUNCTION mymedia.subtitle_chinese(locale text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT lower(split_part(replace(trim(locale),'_','-'),'-',1))
        IN ('zh','zho','chi','cmn','yue','chs','cht')
$$;

-- A fresh scan records a positive match in subtitleTarget, or the empty string
-- for a missing track. A recovered write still has to verify its own digest.
CREATE FUNCTION mymedia.subtitle_needed(info jsonb, locale text, automatic boolean, review boolean, resuming boolean DEFAULT false)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT info IS NOT NULL
    AND CASE WHEN resuming THEN true
             WHEN info ? 'subtitleTarget' THEN info->>'subtitleTarget' IS DISTINCT FROM locale
             ELSE NOT mymedia.subtitle_chinese(locale)
                  OR (coalesce(info->>'chinese','')<>'yes' AND coalesce(info->>'sidecar','no')<>'yes') END
    AND CASE WHEN automatic OR review THEN
                    info->>'captionReview' IS NULL
                    OR (automatic AND NOT mymedia.subtitle_chinese(locale) AND info->>'captionReview'='autoHard')
             ELSE info->>'captionReview'='missing'
                  AND (resuming OR coalesce(info->>'sidecar','no')<>'unknown')
        END
$$;

-- Subscription handoffs use the device and inode across different mount paths.
CREATE INDEX catalog_subscription_identity ON mymedia.catalog
    ((split_part(fingerprint,':',1)), (split_part(fingerprint,':',2))) WHERE NOT removed;

-- upgrade to 25
-- subtitle timing
-- Only a newly imported, unambiguous SRT can opt into timing correction.
-- Existing jobs keep their language, ownership, write receipt and lease.
ALTER TABLE mymedia.subtitle_job ADD COLUMN timing_source text
    CHECK (timing_source IS NULL OR timing_source ~ '^[0-9a-f]{64}$');

CREATE FUNCTION mymedia.subtitle_timing(source text, automatic boolean, review boolean,
                                        private_item boolean, info jsonb, locale text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT coalesce(source ~ '^[0-9a-f]{64}$' AND automatic AND NOT review AND NOT private_item
                 AND info->>'subtitleTarget'=locale
                 AND mymedia.subtitle_needed(info,locale,automatic,review,true),false)
$$;

-- upgrade to 26
-- subtitle identity
-- The file and the accepted catalogue identity are one write receipt. Jobs
-- reserved before this upgrade only have a file digest and keep that behaviour.
ALTER TABLE mymedia.subtitle_job ADD COLUMN archive_identity text
    CHECK (archive_identity IS NULL OR archive_identity ~ '^[0-9a-f]{64}$');

-- Path and content digests of rejected sidecars must survive a crash between
-- the no-clobber write and publication. Never persist the sidecar text here.
ALTER TABLE mymedia.subtitle_job ADD COLUMN reserved_rejections jsonb
    CHECK (reserved_rejections IS NULL OR jsonb_typeof(reserved_rejections)='object');

-- Keep a fixed-size comparison key, not a second copy of the title or aliases.
-- Changes to artwork, unrelated locks and collection timestamps are harmless.
CREATE FUNCTION mymedia.subtitle_identity(l mymedia.library, c mymedia.catalog)
RETURNS text LANGUAGE sql STABLE STRICT PARALLEL SAFE AS $$
    SELECT encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,c.provider,c.external_id,c.year,c.season,c.episode,
        c.fields->>'title',c.fields->>'original',c.fields->>'date',
        ('title'=ANY(c.locked) OR c.fields->'_verifiedTitle' IS DISTINCT FROM 'true'::jsonb)::text,
        ('original'=ANY(c.locked) OR c.fields->'_verifiedOriginal' IS DISTINCT FROM 'true'::jsonb)::text
    ]::text,'UTF8')),'hex')
$$;

-- upgrade to 27
-- library roots
-- Directory names do not determine matching or notification policy.
CREATE OR REPLACE FUNCTION mymedia.remember_work(lib uuid, source text, name text, released text, s text, episodic boolean)
RETURNS jsonb LANGUAGE sql STABLE AS $$
 WITH hits AS (
 SELECT provider,external_id,series,year,season,fields,added_at,id
 FROM mymedia.catalog WHERE library_id=lib AND NOT removed AND external_id<>''
 AND provider IN ('tmdb','tvmaze','bangumi') AND source IN ('auto',provider)
 AND NOT held AND missing_since IS NULL AND problem=''
 AND (episode<>'')=episodic AND (released='' OR year=released OR (year='' AND left(fields->>'date',4)=released))
 AND (provider<>'bangumi' OR season=s)
 AND mymedia.work_names(series,fields) @> ARRAY[mymedia.name_key(name)]
 ), chosen AS (
 SELECT * FROM hits ORDER BY added_at,id LIMIT 1
 ), groups AS (
 SELECT min(fields->>'groupId') AS grp,count(DISTINCT fields->>'groupId') AS n FROM hits WHERE season=s
 )
 SELECT jsonb_strip_nulls(jsonb_build_object('series',series,'year',year,'provider',provider,'id',external_id,'group',nullif(grp,'')))
 FROM chosen,groups WHERE n<=1 AND (SELECT count(DISTINCT (provider,external_id)) FROM hits)=1
$$;

CREATE OR REPLACE FUNCTION mymedia.subtitle_failure_notice() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE lib text; film text; numbered boolean; msg text;
BEGIN
 SELECT l.name,regexp_replace(c.path,'^.*/',''),c.provider='av'
 INTO lib,film,numbered FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE c.id=NEW.item_id;
 IF lib IS NULL THEN RETURN NULL; END IF;
 msg:=CASE WHEN numbered THEN '番号影片' ELSE left(regexp_replace(film,'[[:cntrl:]]',' ','g'),120) END
   ||E'\n'||coalesce(nullif(NEW.stage,''),'字幕处理')
   ||' · '||CASE WHEN numbered THEN '请在后台查看失败原因'
      ELSE coalesce(nullif(left(NEW.detail,240),''),'未返回错误信息') END;
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES('字幕处理失败',lib,msg,now()+interval '15 seconds');
 RETURN NULL;
END $$;

-- upgrade to 28
-- episode rows
-- All steps run under the migrator's transaction and advisory lock. Large
-- libraries can have hundreds of thousands of episodes.
SET LOCAL statement_timeout='15min';

CREATE FUNCTION mymedia.iso_day(v text) RETURNS date LANGUAGE plpgsql IMMUTABLE STRICT AS $$
BEGIN
    IF v ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' THEN RETURN v::date; END IF;
    RETURN NULL;
EXCEPTION WHEN datetime_field_overflow OR invalid_datetime_format THEN RETURN NULL;
END $$;

CREATE TABLE mymedia.guide_episode (
    provider text NOT NULL, external_id text NOT NULL, language text NOT NULL, mapping text NOT NULL,
    position integer NOT NULL CHECK(position>0), season integer, episode integer,
    air date, title text, summary text, extra jsonb NOT NULL DEFAULT '{}',
    PRIMARY KEY(provider,external_id,language,mapping,position),
    FOREIGN KEY(provider,external_id,language,mapping) REFERENCES mymedia.guide ON DELETE CASCADE
);
-- Preserve duplicates and ordering. Ambiguous schedules must fail verification.
CREATE INDEX guide_number ON mymedia.guide_episode(provider,external_id,language,mapping,season,episode) INCLUDE(air);
CREATE FUNCTION mymedia.guide_rows(p text,x text,l text,m text,entries jsonb)
RETURNS SETOF mymedia.guide_episode LANGUAGE sql IMMUTABLE AS $$
    SELECT p,x,l,m,n::int,(v->>'season')::int,(v->>'episode')::int,
        mymedia.iso_day(v->>'air'),v->>'title',v->>'summary',
        v-ARRAY['season','episode','title','summary']-
            CASE WHEN mymedia.iso_day(v->>'air') IS NULL THEN '{}'::text[] ELSE ARRAY['air'] END
    FROM jsonb_array_elements(entries) WITH ORDINALITY t(v,n)
$$;
INSERT INTO mymedia.guide_episode
SELECT e.* FROM mymedia.guide g, mymedia.guide_rows(provider,external_id,language,mapping,entries) e;
CREATE FUNCTION mymedia.save_guide(p text,x text,l text,m text,entries jsonb)
RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO mymedia.guide(provider,external_id,language,mapping) VALUES(p,x,l,m)
    ON CONFLICT(provider,external_id,language,mapping) DO UPDATE SET updated=now();
    DELETE FROM mymedia.guide_episode WHERE (provider,external_id,language,mapping)=(p,x,l,m);
    INSERT INTO mymedia.guide_episode SELECT * FROM mymedia.guide_rows(p,x,l,m,entries);
END $$;
CREATE OR REPLACE VIEW mymedia.episode_inventory AS
WITH sources AS (
    SELECT DISTINCT c.library_id,c.series,c.year,c.provider,c.external_id,l.language,
      CASE WHEN c.provider='bangumi' THEN c.season ELSE c.mapping END mapping
    FROM mymedia.catalog_card c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.series<>'' AND c.episode<>'' AND c.external_id<>''
), planned AS (
    SELECT s.library_id,s.series,s.year,e.season,e.episode,e.air,e.title,e.summary,g.updated
    FROM sources s JOIN mymedia.guide g USING(provider,external_id,language,mapping)
    JOIN mymedia.guide_episode e USING(provider,external_id,language,mapping)
    UNION ALL
    SELECT library_id,series,year,season,episode,NULL,'','',NULL
    FROM mymedia.episode_override WHERE action='expected'
), episodes AS (
    SELECT DISTINCT ON (library_id,series,year,season,episode) * FROM planned
    ORDER BY library_id,series,year,season,episode,updated DESC NULLS LAST,title
), local AS (
    SELECT library_id,series,year,season::int,episode::int,count(*) versions
    FROM mymedia.inventory_card WHERE missing_since IS NULL AND NOT held
      AND season ~ '^[0-9]{1,5}$' AND episode ~ '^[0-9]{1,5}$'
    GROUP BY 1,2,3,4,5
)
SELECT e.*,coalesce(l.versions,0) versions,o.action,
    w.action IS NOT NULL AS work_ignore, s.action IS NOT NULL AS season_ignore,
    CASE WHEN w.action IS NOT NULL OR s.action IS NOT NULL OR o.action='ignore' THEN 'ignored'
         WHEN l.versions>0 OR o.action='present' THEN 'present'
         WHEN o.action='expected' THEN 'missing'
         WHEN e.air IS NULL THEN 'unknown'
         WHEN e.air>(now() AT TIME ZONE 'Asia/Shanghai')::date THEN 'upcoming'
         ELSE 'missing' END AS state
FROM episodes e LEFT JOIN local l USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override o USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override w ON (w.library_id,w.series,w.year,w.season,w.episode)=(e.library_id,e.series,e.year,-1,0)
LEFT JOIN mymedia.episode_override s ON (s.library_id,s.series,s.year,s.season,s.episode)=(e.library_id,e.series,e.year,e.season,0);
ALTER TABLE mymedia.guide DROP COLUMN entries;

CREATE TABLE mymedia.anime_relation (
    subject text REFERENCES mymedia.bangumi_relations ON DELETE CASCADE,
    position integer CHECK(position>0), id text,title text,relation text,extra jsonb NOT NULL DEFAULT '{}',
    PRIMARY KEY(subject,position)
);
INSERT INTO mymedia.anime_relation
SELECT b.subject,n,v->>'id',v->>'title',v->>'relation',v-ARRAY['id','title','relation']
FROM mymedia.bangumi_relations b, jsonb_array_elements(b.entries) WITH ORDINALITY t(v,n);
CREATE OR REPLACE VIEW mymedia.related_anime AS SELECT subject,id,title,relation FROM mymedia.anime_relation;
ALTER TABLE mymedia.bangumi_relations DROP COLUMN entries;
CREATE FUNCTION mymedia.save_relations(s text,entries jsonb) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO mymedia.bangumi_relations(subject) VALUES(s)
    ON CONFLICT(subject) DO UPDATE SET updated=now();
    DELETE FROM mymedia.anime_relation WHERE subject=s;
    INSERT INTO mymedia.anime_relation
    SELECT s,n,v->>'id',v->>'title',v->>'relation',v-ARRAY['id','title','relation']
    FROM jsonb_array_elements(entries) WITH ORDINALITY t(v,n);
END $$;

CREATE TABLE mymedia.anime_broadcast (
    subject integer REFERENCES mymedia.anime_catalog ON DELETE CASCADE,
    position integer CHECK(position>0), id integer NOT NULL, number integer NOT NULL, air date,extra jsonb NOT NULL DEFAULT '{}',
    PRIMARY KEY(subject,position)
);
INSERT INTO mymedia.anime_broadcast
SELECT a.subject,n,(v->>'id')::int,(v->>'number')::int,mymedia.iso_day(v->>'air'),
        v-ARRAY['id','number']-CASE WHEN mymedia.iso_day(v->>'air') IS NULL THEN '{}'::text[] ELSE ARRAY['air'] END
FROM mymedia.anime_catalog a, jsonb_array_elements(a.episodes) WITH ORDINALITY t(v,n);
DROP VIEW mymedia.anime_quarters;
ALTER TABLE mymedia.anime_catalog DROP COLUMN episodes;
CREATE FUNCTION mymedia.add_shows(batch jsonb) RETURNS void LANGUAGE sql AS $$
    INSERT INTO mymedia.anime_catalog SELECT * FROM jsonb_populate_recordset(NULL::mymedia.anime_catalog,batch);
    INSERT INTO mymedia.anime_broadcast
    SELECT (a->>'subject')::int,n,(v->>'id')::int,(v->>'number')::int,mymedia.iso_day(v->>'air'),
        v-ARRAY['id','number']-CASE WHEN mymedia.iso_day(v->>'air') IS NULL THEN '{}'::text[] ELSE ARRAY['air'] END
    FROM jsonb_array_elements(batch) a, jsonb_array_elements(a->'episodes') WITH ORDINALITY t(v,n)
$$;

-- Preserve provider-specific qualifiers when comparing a reviewed mapping.
CREATE TYPE mymedia.tmdb_target AS (
    kind text, tmdb_id integer, season integer, episode integer, extra jsonb
);
CREATE FUNCTION mymedia.target(v jsonb) RETURNS mymedia.tmdb_target
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT v->>'type',(v->>'id')::int,(v->>'season')::int,(v->>'episode')::int,
           v-ARRAY['type','id','season','episode']
$$;
CREATE FUNCTION mymedia.target_json(t mymedia.tmdb_target) RETURNS jsonb
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT t.extra || jsonb_strip_nulls(jsonb_build_object(
        'type',t.kind,'id',t.tmdb_id,'season',t.season,'episode',t.episode))
$$;

CREATE TABLE mymedia.subject_target (
    bangumi integer REFERENCES mymedia.anime_subject ON DELETE CASCADE,
    position integer CHECK(position>0), target mymedia.tmdb_target NOT NULL,
    PRIMARY KEY(bangumi,position)
);
INSERT INTO mymedia.subject_target
SELECT bangumi,n,mymedia.target(v) FROM mymedia.anime_subject,
    jsonb_array_elements(targets) WITH ORDINALITY t(v,n);
CREATE VIEW mymedia.subject_mapping AS
SELECT a.bangumi, t.target AS single_target FROM mymedia.anime_subject a
LEFT JOIN mymedia.subject_target t ON t.bangumi=a.bangumi AND t.position=1
    AND NOT EXISTS(SELECT FROM mymedia.subject_target b WHERE b.bangumi=a.bangumi AND b.position=2);

CREATE TABLE mymedia.episode_target (
    bangumi_episode integer REFERENCES mymedia.anime_episode ON DELETE CASCADE,
    position integer CHECK(position>0), target mymedia.tmdb_target NOT NULL,
    PRIMARY KEY(bangumi_episode,position)
);
INSERT INTO mymedia.episode_target
SELECT bangumi_episode,n,mymedia.target(v) FROM mymedia.anime_episode,
    jsonb_array_elements(targets) WITH ORDINALITY t(v,n);
CREATE VIEW mymedia.episode_mapping AS
SELECT a.bangumi_episode,a.bangumi, t.target AS single_target FROM mymedia.anime_episode a
LEFT JOIN mymedia.episode_target t ON t.bangumi_episode=a.bangumi_episode AND t.position=1
    AND NOT EXISTS(SELECT FROM mymedia.episode_target b WHERE b.bangumi_episode=a.bangumi_episode AND b.position=2);

CREATE INDEX episode_reverse ON mymedia.episode_target
    (((target).tmdb_id),((target).season),((target).episode))
    WHERE position=1 AND (target).kind='tv';
CREATE FUNCTION mymedia.episode_targets(bid integer) RETURNS jsonb
LANGUAGE sql STABLE STRICT AS $$
    SELECT jsonb_agg(mymedia.target_json(target) ORDER BY position)
    FROM mymedia.episode_target WHERE bangumi_episode=bid
$$;
CREATE VIEW mymedia.anime_quarters AS
 SELECT a.*,date_trunc('quarter',premiere::timestamp)::date quarter_start,
    (SELECT count(*)::int FROM mymedia.anime_broadcast b WHERE b.subject=a.subject) listed,
    m.single_target
 FROM mymedia.anime_catalog a LEFT JOIN mymedia.subject_mapping m ON m.bangumi=a.subject
 WHERE premiere IS NOT NULL;

ALTER TABLE mymedia.anime_identification ADD COLUMN verified mymedia.tmdb_target;
UPDATE mymedia.anime_identification SET verified=mymedia.target(verified_target) WHERE verified_target IS NOT NULL;
CREATE OR REPLACE VIEW mymedia.metadata_checks AS
WITH items AS (
 SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,
 c.fields->>'episodeAirDate' air,c.fields->>'episodeTitle' title,c.fields->>'episodeSummary' summary,
 c.fields->>'still' still,i.bangumi_episode,i.air::text expected,e.single_target,i.verified,c.note,
 coalesce(CASE WHEN c.provider='tmdb' THEN nullif(c.external_id,'') END,c.fields->>'_tmdbHint',substring(c.path from '(?i)\[tmdbid=([0-9]+)\]')) tag,c.library_id
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.episode_mapping e ON e.bangumi_episode=i.bangumi_episode
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('anime','tv','series') AND c.episode<>'' AND c.season<>''
), checked AS (
 SELECT id,series,season,episode,revision,bangumi_episode,mymedia.episode_targets(bangumi_episode) targets,concat_ws('、',
 CASE WHEN (note LIKE '%映射%' OR note='已采集，分集资料待自动复查') OR bangumi_episode IS NOT NULL AND ((verified IS DISTINCT FROM NULL AND single_target IS DISTINCT FROM verified) OR (single_target).kind IS DISTINCT FROM 'tv' OR (single_target).tmdb_id::text IS DISTINCT FROM tag) THEN '映射冲突' END,
 CASE WHEN expected IS NOT NULL AND expected IS DISTINCT FROM air THEN '日期不符' END,
 CASE WHEN coalesce(air,'')='' THEN '缺播出日期' END,
 CASE WHEN coalesce(title,'')='' THEN '缺标题' END,
 CASE WHEN coalesce(summary,'')='' THEN '缺简介' END,
 CASE WHEN coalesce(still,'')='' THEN '缺剧照' END,
 CASE WHEN language LIKE 'zh%' AND (concat(title,summary) ~ '[ぁ-ゖ가-힣]' OR concat(title,summary) ~ '[ァ-ヺｦ-ﾟ]{4}') THEN '非中文' END,
 CASE WHEN title<>'' AND air<>'' AND min(season) OVER w<>max(season) OVER w THEN '跨季重复' END) issues
 FROM items WINDOW w AS (PARTITION BY library_id,series,provider,external_id,air,title)
)
SELECT * FROM checked WHERE issues<>'';

CREATE OR REPLACE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce((mapped.t).season::text,season) season,coalesce((mapped.t).episode::text,episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified,e.single_target) t FROM mymedia.anime_identification i LEFT JOIN mymedia.episode_mapping e USING(bangumi_episode)
        JOIN mymedia.catalog c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND (i.verified).tmdb_id::text=card.external_id) OR (e.single_target IS DISTINCT FROM NULL
        AND (e.single_target).kind='tv' AND (e.single_target).tmdb_id::text=card.external_id AND (i.verified IS NULL OR i.verified=e.single_target))) AND coalesce(card.tag,c.fields->>'_tmdbHint',card.external_id)=card.external_id AND c.fields->>'episodeAirDate'=i.air::text
      ) mapped ON true;

ALTER TABLE mymedia.anime_identification DROP CONSTRAINT has_identity, DROP COLUMN verified_target,
    ADD CONSTRAINT has_identity CHECK(bangumi_episode IS NOT NULL OR (verified).tmdb_id IS NOT NULL);
ALTER TABLE mymedia.anime_episode DROP COLUMN targets;
ALTER TABLE mymedia.anime_subject DROP COLUMN targets;

-- upgrade to 29
-- catalog
-- catalog_item owns the data. catalog is a simple updatable projection for
-- consumers that need a complete document (provider merge, API, search).
-- The input triggers consume whole documents and retain only extensions.
SET LOCAL statement_timeout='15min';
ALTER TABLE mymedia.catalog RENAME TO catalog_item;
ALTER TABLE mymedia.catalog_item RENAME COLUMN fields TO metadata_extra;
ALTER TABLE mymedia.catalog_item RENAME COLUMN media_info TO probe_extra;
DROP INDEX mymedia.catalog_subject, mymedia.catalog_air_day, mymedia.catalog_names, mymedia.catalog_translated_work;
DROP TRIGGER sync_catalog_card ON mymedia.catalog_item;
DROP TRIGGER shelf_updated ON mymedia.catalog_item;
CREATE TYPE mymedia.probe AS (
    video text, resolution text, container text, range text, hdr text,
    mandarin text, chinese text, sidecar text, atmos text, "captionReview" text,
    "subtitleTarget" text, "pixelFormat" text, "videoProfile" text, "frameRate" text, "hdrFormat" text,
    duration double precision, width integer, height integer,
    bitrate bigint, "videoBitrate" bigint, "fileBytes" bigint, audio text[], "trackLabels" text[]
);
ALTER TABLE mymedia.catalog_item
    ADD COLUMN meta_tags text,
    ADD COLUMN meta_companies text,
    ADD COLUMN meta_distributors text,
    ADD COLUMN meta_voices text,
    ADD COLUMN meta_directors text,
    ADD COLUMN meta_classification text,
    ADD COLUMN meta_runtime text,
    ADD COLUMN meta_duration text,
    ADD COLUMN meta_resolution text,
    ADD COLUMN meta_episode_count text,
    ADD COLUMN meta_season_count text,
    ADD COLUMN meta_title text,
    ADD COLUMN meta_original text,
    ADD COLUMN meta_summary text,
    ADD COLUMN meta_date text,
    ADD COLUMN meta_filming_date text,
    ADD COLUMN meta_episode_title text,
    ADD COLUMN meta_episode_summary text,
    ADD COLUMN meta_season_title text,
    ADD COLUMN meta_still text,
    ADD COLUMN meta_poster text,
    ADD COLUMN meta_season_poster text,
    ADD COLUMN meta_backdrop text,
    ADD COLUMN meta_landscape text,
    ADD COLUMN meta_logo text,
    ADD COLUMN meta_gallery text,
    ADD COLUMN meta_genres text,
    ADD COLUMN meta_characters text,
    ADD COLUMN meta_country text,
    ADD COLUMN meta_language text,
    ADD COLUMN meta_status text,
    ADD COLUMN meta_movie_series text,
    ADD COLUMN meta_media_type text,
    ADD COLUMN meta_group_id text,
    ADD COLUMN meta_bangumi_id text,
    ADD COLUMN meta_tmdb_hint text,
    ADD COLUMN meta_set_movie text,
    ADD COLUMN meta_set_id text,
    ADD COLUMN meta_episode_fallback text,
    ADD COLUMN meta_release_name text,
    ADD COLUMN meta_source_aliases text,
    ADD COLUMN meta_aliases text,
    ADD COLUMN meta_rating text,
    ADD COLUMN meta_votes text,
    ADD COLUMN meta_summary_source text,
    ADD COLUMN meta_episode_summary_source text,
    ADD COLUMN meta_cast text,
    ADD COLUMN meta_voice_actors text,
    ADD COLUMN meta_actresses text,
    ADD COLUMN meta_actors text,
    ADD COLUMN meta_other_cast text,
    ADD COLUMN meta_director text,
    ADD COLUMN meta_writer text,
    ADD COLUMN meta_studio text,
    ADD COLUMN meta_tagline text,
    ADD COLUMN meta_automatic boolean,
    ADD COLUMN meta_verified_title boolean,
    ADD COLUMN meta_verified_original boolean,
    ADD COLUMN meta_inferred_chapter boolean,
    ADD COLUMN episode_air_date date,
    ADD COLUMN probe mymedia.probe,
    ADD COLUMN generated_subtitle_digest text GENERATED ALWAYS AS
        (probe_extra->'generatedSubtitle'->>'digest') STORED,
    ADD COLUMN has_tracks boolean NOT NULL DEFAULT false;

CREATE TABLE mymedia.catalog_identifier (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    provider text, external_id text NOT NULL, PRIMARY KEY(item_id,provider)
);
CREATE INDEX catalog_external ON mymedia.catalog_identifier(provider,external_id)
    WHERE length(external_id)<=256;
CREATE TABLE mymedia.catalog_credit (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    position integer CHECK(position>0), person_id text, name text, role text, character_name text,
    extra jsonb NOT NULL, PRIMARY KEY(item_id,position)
);
CREATE INDEX credit_person ON mymedia.catalog_credit(person_id) WHERE person_id ~ '^[1-9][0-9]{0,9}$';
CREATE TABLE mymedia.catalog_translation (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    field text, source_text text, translated text, target_language text,
    PRIMARY KEY(item_id,field)
);
CREATE TABLE mymedia.catalog_rating (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    provider text, score text, votes text, PRIMARY KEY(item_id,provider)
);
CREATE TABLE mymedia.catalog_track (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    position integer CHECK(position>0), kind text, codec text, profile text, language text,
    title text, channels integer, rate text, bitrate text,
    extra jsonb NOT NULL, PRIMARY KEY(item_id,position)
);
CREATE TABLE mymedia.catalog_content (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE,
    position integer CHECK(position>0), title text, section text, line bigint, start_ms bigint,
    extra jsonb NOT NULL, PRIMARY KEY(item_id,position)
);

-- A non-string provider extension, including explicit JSON null, must keep
-- its original representation. Only consume keys that round-trip exactly.
CREATE FUNCTION mymedia.unpack_metadata() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    f jsonb := NEW.metadata_extra;
    k text;
    v jsonb;
    src jsonb;
    dst jsonb;
    lang jsonb;
BEGIN
    IF jsonb_typeof(f)<>'object' THEN RAISE EXCEPTION 'Invalid metadata for %', NEW.id; END IF;
    IF TG_OP='INSERT' AND f='{}' THEN RETURN NEW; END IF;
    NEW.meta_tags := CASE WHEN jsonb_typeof(f->'tags')='string' THEN f->>'tags' END;
    NEW.meta_companies := CASE WHEN jsonb_typeof(f->'companies')='string' THEN f->>'companies' END;
    NEW.meta_distributors := CASE WHEN jsonb_typeof(f->'distributors')='string' THEN f->>'distributors' END;
    NEW.meta_voices := CASE WHEN jsonb_typeof(f->'voices')='string' THEN f->>'voices' END;
    NEW.meta_directors := CASE WHEN jsonb_typeof(f->'directors')='string' THEN f->>'directors' END;
    NEW.meta_classification := CASE WHEN jsonb_typeof(f->'classification')='string' THEN f->>'classification' END;
    NEW.meta_runtime := CASE WHEN jsonb_typeof(f->'runtime')='string' THEN f->>'runtime' END;
    NEW.meta_duration := CASE WHEN jsonb_typeof(f->'duration')='string' THEN f->>'duration' END;
    NEW.meta_resolution := CASE WHEN jsonb_typeof(f->'resolution')='string' THEN f->>'resolution' END;
    NEW.meta_episode_count := CASE WHEN jsonb_typeof(f->'episodeCount')='string' THEN f->>'episodeCount' END;
    NEW.meta_season_count := CASE WHEN jsonb_typeof(f->'seasonCount')='string' THEN f->>'seasonCount' END;
    NEW.meta_title := CASE WHEN jsonb_typeof(f->'title')='string' THEN (f->>'title') END;
    NEW.meta_original := CASE WHEN jsonb_typeof(f->'original')='string' THEN (f->>'original') END;
    NEW.meta_summary := CASE WHEN jsonb_typeof(f->'summary')='string' THEN (f->>'summary') END;
    NEW.meta_date := CASE WHEN jsonb_typeof(f->'date')='string' THEN (f->>'date') END;
    NEW.meta_filming_date := CASE WHEN jsonb_typeof(f->'filmingDate')='string' THEN (f->>'filmingDate') END;
    NEW.meta_episode_title := CASE WHEN jsonb_typeof(f->'episodeTitle')='string' THEN (f->>'episodeTitle') END;
    NEW.meta_episode_summary := CASE WHEN jsonb_typeof(f->'episodeSummary')='string' THEN (f->>'episodeSummary') END;
    NEW.meta_season_title := CASE WHEN jsonb_typeof(f->'seasonTitle')='string' THEN (f->>'seasonTitle') END;
    NEW.meta_still := CASE WHEN jsonb_typeof(f->'still')='string' THEN (f->>'still') END;
    NEW.meta_poster := CASE WHEN jsonb_typeof(f->'poster')='string' THEN (f->>'poster') END;
    NEW.meta_season_poster := CASE WHEN jsonb_typeof(f->'seasonPoster')='string' THEN (f->>'seasonPoster') END;
    NEW.meta_backdrop := CASE WHEN jsonb_typeof(f->'backdrop')='string' THEN (f->>'backdrop') END;
    NEW.meta_landscape := CASE WHEN jsonb_typeof(f->'landscape')='string' THEN (f->>'landscape') END;
    NEW.meta_logo := CASE WHEN jsonb_typeof(f->'logo')='string' THEN (f->>'logo') END;
    NEW.meta_gallery := CASE WHEN jsonb_typeof(f->'gallery')='string' THEN (f->>'gallery') END;
    NEW.meta_genres := CASE WHEN jsonb_typeof(f->'genres')='string' THEN (f->>'genres') END;
    NEW.meta_characters := CASE WHEN jsonb_typeof(f->'characters')='string' THEN (f->>'characters') END;
    NEW.meta_country := CASE WHEN jsonb_typeof(f->'country')='string' THEN (f->>'country') END;
    NEW.meta_language := CASE WHEN jsonb_typeof(f->'language')='string' THEN (f->>'language') END;
    NEW.meta_status := CASE WHEN jsonb_typeof(f->'status')='string' THEN (f->>'status') END;
    NEW.meta_movie_series := CASE WHEN jsonb_typeof(f->'movieSeries')='string' THEN (f->>'movieSeries') END;
    NEW.meta_media_type := CASE WHEN jsonb_typeof(f->'mediaType')='string' THEN (f->>'mediaType') END;
    NEW.meta_group_id := CASE WHEN jsonb_typeof(f->'groupId')='string' THEN (f->>'groupId') END;
    NEW.meta_bangumi_id := CASE WHEN jsonb_typeof(f->'bangumiId')='string' THEN (f->>'bangumiId') END;
    NEW.meta_tmdb_hint := CASE WHEN jsonb_typeof(f->'_tmdbHint')='string' THEN (f->>'_tmdbHint') END;
    NEW.meta_set_movie := CASE WHEN jsonb_typeof(f->'_setMovie')='string' THEN (f->>'_setMovie') END;
    NEW.meta_set_id := CASE WHEN jsonb_typeof(f->'_setId')='string' THEN (f->>'_setId') END;
    NEW.meta_episode_fallback := CASE WHEN jsonb_typeof(f->'_episodeFallback')='string' THEN (f->>'_episodeFallback') END;
    NEW.meta_release_name := CASE WHEN jsonb_typeof(f->'_releaseName')='string' THEN (f->>'_releaseName') END;
    NEW.meta_source_aliases := CASE WHEN jsonb_typeof(f->'_sourceAliases')='string' THEN (f->>'_sourceAliases') END;
    NEW.meta_aliases := CASE WHEN jsonb_typeof(f->'aliases')='string' THEN (f->>'aliases') END;
    NEW.meta_rating := CASE WHEN jsonb_typeof(f->'rating')='string' THEN (f->>'rating') END;
    NEW.meta_votes := CASE WHEN jsonb_typeof(f->'votes')='string' THEN (f->>'votes') END;
    NEW.meta_summary_source := CASE WHEN jsonb_typeof(f->'_summarySource')='string' THEN (f->>'_summarySource') END;
    NEW.meta_episode_summary_source := CASE WHEN jsonb_typeof(f->'_episodeSummarySource')='string' THEN (f->>'_episodeSummarySource') END;
    NEW.meta_cast := CASE WHEN jsonb_typeof(f->'cast')='string' THEN (f->>'cast') END;
    NEW.meta_voice_actors := CASE WHEN jsonb_typeof(f->'voice_actors')='string' THEN (f->>'voice_actors') END;
    NEW.meta_actresses := CASE WHEN jsonb_typeof(f->'actresses')='string' THEN (f->>'actresses') END;
    NEW.meta_actors := CASE WHEN jsonb_typeof(f->'actors')='string' THEN (f->>'actors') END;
    NEW.meta_other_cast := CASE WHEN jsonb_typeof(f->'other_cast')='string' THEN (f->>'other_cast') END;
    NEW.meta_director := CASE WHEN jsonb_typeof(f->'director')='string' THEN (f->>'director') END;
    NEW.meta_writer := CASE WHEN jsonb_typeof(f->'writer')='string' THEN (f->>'writer') END;
    NEW.meta_studio := CASE WHEN jsonb_typeof(f->'studio')='string' THEN (f->>'studio') END;
    NEW.meta_tagline := CASE WHEN jsonb_typeof(f->'tagline')='string' THEN (f->>'tagline') END;
    NEW.meta_automatic := CASE WHEN jsonb_typeof(f->'_automatic')='boolean' THEN (f->>'_automatic')::boolean END;
    NEW.meta_verified_title := CASE WHEN jsonb_typeof(f->'_verifiedTitle')='boolean' THEN (f->>'_verifiedTitle')::boolean END;
    NEW.meta_verified_original := CASE WHEN jsonb_typeof(f->'_verifiedOriginal')='boolean' THEN (f->>'_verifiedOriginal')::boolean END;
    NEW.meta_inferred_chapter := CASE WHEN jsonb_typeof(f->'_inferredChapter')='boolean' THEN (f->>'_inferredChapter')::boolean END;

    NEW.episode_air_date := mymedia.iso_day(f->>'episodeAirDate');
    f := f - ARRAY(SELECT key FROM jsonb_each(f) WHERE
        (jsonb_typeof(value)='string' AND key IN (
            'title','original','summary','date','filmingDate','episodeTitle','episodeSummary',
            'seasonTitle','still','poster','seasonPoster','backdrop','landscape','logo',
            'gallery','genres','characters','country','language','status','movieSeries',
            'mediaType','groupId','bangumiId','_tmdbHint','_setMovie','_setId','_episodeFallback',
            '_releaseName','_sourceAliases','aliases','rating','votes','_summarySource','_episodeSummarySource',
            'cast','voice_actors','actresses','actors','other_cast','director','writer',
            'studio','tagline',
            'tags','companies','distributors','voices','directors','classification','runtime','duration','resolution','episodeCount','seasonCount'))
        OR (jsonb_typeof(value)='boolean' AND key IN ('_automatic','_verifiedTitle','_verifiedOriginal','_inferredChapter'))
        OR (key='episodeAirDate' AND NEW.episode_air_date IS NOT NULL));

    -- No child rows can exist before the one-time backfill.
    IF TG_OP='UPDATE' AND TG_NARGS=0 THEN
        DELETE FROM mymedia.catalog_identifier WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_credit WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_translation WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_rating WHERE item_id=NEW.id;
    END IF;
    IF jsonb_typeof(f->'_credits')='array' AND NOT jsonb_path_exists(f->'_credits','$[*] ? (@.type() != "object")') THEN
        INSERT INTO mymedia.catalog_credit
        SELECT NEW.id,n,entry->>'id',entry->>'name',entry->>'role',entry->>'character',
            entry-ARRAY(SELECT key FROM jsonb_each(entry)
                WHERE key IN ('id','name','role','character') AND jsonb_typeof(value)='string')
        FROM jsonb_array_elements(f->'_credits') WITH ORDINALITY a(entry,n);
        IF jsonb_array_length(f->'_credits')>0 THEN f := f-'_credits'; END IF;
    END IF;
    FOR k,v IN SELECT key,value FROM jsonb_each(f) WHERE jsonb_typeof(value)='string' LOOP
        IF k IN ('tmdb','imdb','tvdb','wikidata','tvmaze') THEN
            INSERT INTO mymedia.catalog_identifier VALUES(NEW.id,k,f->>k);
            f := f-k;
        ELSIF k ~ '^[a-zA-Z0-9]+(Score|Votes)$' THEN
            INSERT INTO mymedia.catalog_rating AS r VALUES(NEW.id,left(k,-5),
                CASE WHEN right(k,5)='Score' THEN f->>k END,
                CASE WHEN right(k,5)='Votes' THEN f->>k END)
            ON CONFLICT(item_id,provider) DO UPDATE
            SET score=coalesce(excluded.score,r.score), votes=coalesce(excluded.votes,r.votes);
            f := f-k;
        END IF;
    END LOOP;
    src := f->'_machineSource'; dst := f->'_machine'; lang := f->'_machineTarget';
    IF coalesce(jsonb_typeof(src),'object')='object' AND coalesce(jsonb_typeof(dst),'object')='object'
        AND coalesce(jsonb_typeof(lang),'object')='object' THEN
        FOR k IN SELECT jsonb_object_keys(coalesce(src,'{}')||coalesce(dst,'{}')||coalesce(lang,'{}')) LOOP
            IF coalesce(jsonb_typeof(src->k),'string')='string' AND coalesce(jsonb_typeof(dst->k),'string')='string'
                AND coalesce(jsonb_typeof(lang->k),'string')='string' THEN
                INSERT INTO mymedia.catalog_translation VALUES(NEW.id,k,src->>k,dst->>k,lang->>k);
                src := src-k; dst := dst-k; lang := lang-k;
            END IF;
        END LOOP;
        IF src IS NOT NULL THEN f:=jsonb_set(f,'{_machineSource}',src); END IF;
        IF dst IS NOT NULL THEN f:=jsonb_set(f,'{_machine}',dst); END IF;
        IF lang IS NOT NULL THEN f:=jsonb_set(f,'{_machineTarget}',lang); END IF;
    END IF;
    NEW.metadata_extra := f;
    RETURN NEW;
END $$;

CREATE FUNCTION mymedia.track_rows(item uuid, tracks jsonb)
RETURNS SETOF mymedia.catalog_track LANGUAGE sql IMMUTABLE AS $$
    SELECT item,n::int,v->>'kind',v->>'codec',v->>'profile',v->>'language',v->>'title',
        CASE WHEN v->>'channels' ~ '^[0-9]{1,9}$' THEN (v->>'channels')::int END,v->>'rate',v->>'bitrate',
        v-ARRAY(SELECT key FROM jsonb_each(v) WHERE
            (key IN ('kind','codec','profile','language','title','rate','bitrate') AND jsonb_typeof(value)='string')
            OR (key='channels' AND jsonb_typeof(value)='number' AND value::text ~ '^[0-9]{1,9}$'))
    FROM jsonb_array_elements(tracks) WITH ORDINALITY t(v,n)
$$;
CREATE FUNCTION mymedia.content_rows(item uuid, contents jsonb)
RETURNS SETOF mymedia.catalog_content LANGUAGE sql IMMUTABLE AS $$
    SELECT item,n::int,v->>'title',v->>'group',(v->>'line')::bigint,(v->>'startMs')::bigint,
        v-ARRAY(SELECT key FROM jsonb_each(v) WHERE
            (key IN ('title','group') AND jsonb_typeof(value)='string')
            OR (key IN ('line','startMs') AND jsonb_typeof(value)='number'))
    FROM jsonb_array_elements(contents) WITH ORDINALITY t(v,n)
$$;
INSERT INTO mymedia.catalog_content
SELECT r.* FROM mymedia.catalog_item c, mymedia.content_rows(c.id,c.contents) r;

CREATE FUNCTION mymedia.unpack_probe() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    data jsonb := NEW.probe_extra;
    known jsonb;
BEGIN
    IF TG_OP='UPDATE' AND OLD.has_tracks THEN DELETE FROM mymedia.catalog_track WHERE item_id=NEW.id; END IF;
    NEW.has_tracks := coalesce(jsonb_typeof(data->'tracks')='array',false);
    IF NEW.has_tracks THEN
        INSERT INTO mymedia.catalog_track SELECT * FROM mymedia.track_rows(NEW.id,data->'tracks');
        data := data-'tracks';
    END IF;
    IF data IS NULL THEN NEW.probe:=NULL; RETURN NEW; END IF;
    IF jsonb_typeof(data)<>'object' THEN RAISE EXCEPTION 'Invalid probe for %', NEW.id; END IF;
    SELECT coalesce(jsonb_object_agg(key,value),'{}') INTO known FROM jsonb_each(data)
    WHERE (key IN ('video','resolution','container','range','hdr','mandarin','chinese','sidecar','atmos','captionReview','subtitleTarget','pixelFormat','videoProfile','frameRate','hdrFormat') AND jsonb_typeof(value)='string')
       OR (key IN ('duration','width','height','bitrate','videoBitrate','fileBytes') AND jsonb_typeof(value)='number'
           AND (key='duration' OR value::text ~ '^[0-9]{1,18}$')
           AND (key NOT IN ('width','height') OR length(value::text)<=9))
       OR (key IN ('audio','trackLabels') AND jsonb_typeof(value)='array'
           AND NOT jsonb_path_exists(value,'$[*] ? (@.type() != "string")'));
    NEW.probe := jsonb_populate_record(NULL::mymedia.probe,known);
    NEW.probe_extra := data-ARRAY(SELECT jsonb_object_keys(known));
    RETURN NEW;
END $$;
CREATE TRIGGER unpack_metadata BEFORE INSERT OR UPDATE OF metadata_extra ON mymedia.catalog_item
    FOR EACH ROW EXECUTE FUNCTION mymedia.unpack_metadata('backfill');
CREATE TRIGGER unpack_probe BEFORE INSERT OR UPDATE OF probe_extra ON mymedia.catalog_item
    FOR EACH ROW EXECUTE FUNCTION mymedia.unpack_probe();

-- No revision, ownership, shelf timestamp or outbox changes during backfill.
UPDATE mymedia.catalog_item SET metadata_extra=metadata_extra,probe_extra=probe_extra;
SET CONSTRAINTS ALL IMMEDIATE;
DROP TRIGGER unpack_metadata ON mymedia.catalog_item;
CREATE TRIGGER unpack_metadata BEFORE INSERT OR UPDATE OF metadata_extra ON mymedia.catalog_item
    FOR EACH ROW EXECUTE FUNCTION mymedia.unpack_metadata();
ALTER TABLE mymedia.catalog_item DROP COLUMN contents;
SET CONSTRAINTS ALL DEFERRED;

CREATE FUNCTION mymedia.metadata_json(c mymedia.catalog_item) RETURNS jsonb LANGUAGE sql STABLE AS $$
    SELECT c.metadata_extra || jsonb_strip_nulls(
    jsonb_build_object(
        'title',c.meta_title, 'original',c.meta_original, 'summary',c.meta_summary,
        'date',c.meta_date, 'filmingDate',c.meta_filming_date, 'episodeTitle',c.meta_episode_title,
        'episodeSummary',c.meta_episode_summary, 'seasonTitle',c.meta_season_title, 'still',c.meta_still,
        'poster',c.meta_poster, 'seasonPoster',c.meta_season_poster, 'backdrop',c.meta_backdrop,
        'landscape',c.meta_landscape, 'logo',c.meta_logo, 'gallery',c.meta_gallery,
        'genres',c.meta_genres, 'characters',c.meta_characters, 'country',c.meta_country,
        'language',c.meta_language, 'status',c.meta_status, 'movieSeries',c.meta_movie_series,
        'mediaType',c.meta_media_type, 'groupId',c.meta_group_id, 'bangumiId',c.meta_bangumi_id,
        '_tmdbHint',c.meta_tmdb_hint, '_setMovie',c.meta_set_movie, '_setId',c.meta_set_id,
        '_episodeFallback',c.meta_episode_fallback, '_releaseName',c.meta_release_name, '_sourceAliases',c.meta_source_aliases,
        'aliases',c.meta_aliases, 'rating',c.meta_rating, 'votes',c.meta_votes,
        '_summarySource',c.meta_summary_source, '_episodeSummarySource',c.meta_episode_summary_source, 'cast',c.meta_cast,
        'voice_actors',c.meta_voice_actors, 'actresses',c.meta_actresses, 'actors',c.meta_actors,
        'other_cast',c.meta_other_cast) ||
    jsonb_build_object(
        'tags',c.meta_tags,
        'companies',c.meta_companies,
        'distributors',c.meta_distributors,
        'voices',c.meta_voices,
        'directors',c.meta_directors,
        'classification',c.meta_classification,
        'runtime',c.meta_runtime,
        'duration',c.meta_duration,
        'resolution',c.meta_resolution,
        'episodeCount',c.meta_episode_count,
        'seasonCount',c.meta_season_count,
        'director',c.meta_director, 'writer',c.meta_writer, 'studio',c.meta_studio,
        'tagline',c.meta_tagline, '_automatic',c.meta_automatic, '_verifiedTitle',c.meta_verified_title,
        '_verifiedOriginal',c.meta_verified_original, '_inferredChapter',c.meta_inferred_chapter, 'episodeAirDate',c.episode_air_date))
    || coalesce((SELECT jsonb_build_object('_credits',jsonb_agg(jsonb_strip_nulls(jsonb_build_object(
        'id',person_id,'name',name,'role',role,'character',character_name))||extra ORDER BY position))
        FROM mymedia.catalog_credit WHERE item_id=c.id HAVING count(*)>0),'{}')
    || coalesce((SELECT jsonb_object_agg(provider,external_id) FROM mymedia.catalog_identifier WHERE item_id=c.id),'{}')
    || coalesce((SELECT jsonb_object_agg(k,v) FROM mymedia.catalog_rating r,
        LATERAL (VALUES(provider||'Score',score),(provider||'Votes',votes)) a(k,v)
        WHERE r.item_id=c.id AND v IS NOT NULL),'{}')
    || coalesce((SELECT jsonb_object_agg(k,coalesce(c.metadata_extra->k,'{}')||entries) FROM (
        SELECT k,jsonb_object_agg(field,v) entries FROM mymedia.catalog_translation t,
        LATERAL (VALUES('_machineSource',source_text),('_machine',translated),('_machineTarget',target_language)) a(k,v)
        WHERE t.item_id=c.id AND v IS NOT NULL GROUP BY k) maps),'{}')
$$;
CREATE FUNCTION mymedia.track_json(t mymedia.catalog_track) RETURNS jsonb LANGUAGE sql STABLE AS $$
    SELECT jsonb_strip_nulls(to_jsonb(t)-ARRAY['item_id','position','extra'])||t.extra
$$;
CREATE FUNCTION mymedia.content_json(r mymedia.catalog_content) RETURNS jsonb LANGUAGE sql STABLE AS $$
    SELECT jsonb_strip_nulls(jsonb_build_object('title',r.title,'group',r.section,'line',r.line,'startMs',r.start_ms))||r.extra
$$;
CREATE FUNCTION mymedia.probe_json(c mymedia.catalog_item) RETURNS jsonb LANGUAGE sql STABLE AS $$
    SELECT jsonb_strip_nulls(to_jsonb(c.probe)) || c.probe_extra ||
        CASE WHEN c.has_tracks THEN jsonb_build_object('tracks',coalesce((
            SELECT jsonb_agg(mymedia.track_json(t) ORDER BY position)
            FROM mymedia.catalog_track t WHERE t.item_id=c.id),'[]')) ELSE '{}'::jsonb END
$$;
CREATE VIEW mymedia.catalog AS
    SELECT c.*, mymedia.metadata_json(c) fields, mymedia.probe_json(c) media_info,
        coalesce((SELECT jsonb_agg(mymedia.content_json(t) ORDER BY position)
            FROM mymedia.catalog_content t WHERE t.item_id=c.id),'[]') contents
    FROM mymedia.catalog_item c;

-- Compare the incoming payload before unpack_metadata consumes it.
CREATE OR REPLACE FUNCTION mymedia.record_change_time() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (NEW.fingerprint,NEW.series,NEW.episode,NEW.removed)
         IS DISTINCT FROM (OLD.fingerprint,OLD.series,OLD.episode,OLD.removed)
    THEN NEW.changed_at:=now(); END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER shelf_updated BEFORE UPDATE ON mymedia.catalog_item
    FOR EACH ROW EXECUTE FUNCTION mymedia.record_change_time();
CREATE FUNCTION mymedia.metadata_time() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.metadata_extra IS DISTINCT FROM mymedia.metadata_json(OLD) THEN NEW.changed_at:=now(); END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER metadata_time BEFORE UPDATE OF metadata_extra ON mymedia.catalog_item
    FOR EACH ROW EXECUTE FUNCTION mymedia.metadata_time();

CREATE FUNCTION mymedia.catalog_subject(provider text,external_id text,bangumi text)
RETURNS text LANGUAGE sql IMMUTABLE AS $$
    SELECT nullif(CASE WHEN provider='bangumi' THEN external_id ELSE bangumi END,'')
$$;
CREATE INDEX catalog_subject ON mymedia.catalog_item(mymedia.catalog_subject(provider,external_id,meta_bangumi_id))
 WHERE NOT removed AND mymedia.catalog_subject(provider,external_id,meta_bangumi_id) IS NOT NULL;
CREATE INDEX catalog_air_day ON mymedia.catalog_item(episode_air_date)
 WHERE NOT removed AND NOT held AND missing_since IS NULL AND episode<>'' AND problem='';
CREATE INDEX catalog_translated_work ON mymedia.catalog_item(library_id,provider,external_id)
 WHERE NOT removed;

CREATE FUNCTION mymedia.catalog_names(series text,title text,original text,release text,aliases text,other text)
RETURNS text[] LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT array_agg(DISTINCT mymedia.name_key(v)) FROM unnest(
        ARRAY[series,title,original,release]||string_to_array(coalesce(aliases,''),'、')
        ||string_to_array(coalesce(other,''),'、')) v WHERE length(mymedia.name_key(v))>=2
$$;
CREATE INDEX catalog_names ON mymedia.catalog_item USING gin(mymedia.catalog_names(
    series,meta_title,meta_original,meta_release_name,meta_aliases,meta_source_aliases))
    WHERE NOT removed AND external_id<>'';
CREATE INDEX translation_title ON mymedia.catalog_translation(md5(mymedia.name_key(source_text))) WHERE field='title';
-- Directory names do not determine matching or notification policy.
CREATE OR REPLACE FUNCTION mymedia.remember_work(lib uuid, source text, name text, released text, s text, episodic boolean)
RETURNS jsonb LANGUAGE sql STABLE AS $$
 WITH hits AS (
 SELECT provider,external_id,series,year,season,meta_group_id,added_at,id
 FROM mymedia.catalog WHERE library_id=lib AND NOT removed AND external_id<>''
 AND provider IN ('tmdb','tvmaze','bangumi') AND source IN ('auto',provider)
 AND NOT held AND missing_since IS NULL AND problem=''
 AND (episode<>'')=episodic AND (released='' OR year=released OR (year='' AND left(meta_date,4)=released))
 AND (provider<>'bangumi' OR season=s)
 AND (mymedia.catalog_names(series,meta_title,meta_original,meta_release_name,meta_aliases,meta_source_aliases) @> ARRAY[mymedia.name_key(name)]
      OR id IN (SELECT item_id FROM mymedia.catalog_translation WHERE field='title'
          AND length(mymedia.name_key(name))>=2 AND md5(mymedia.name_key(source_text))=md5(mymedia.name_key(name))
          AND mymedia.name_key(source_text)=mymedia.name_key(name)))
 ), chosen AS (
 SELECT * FROM hits ORDER BY added_at,id LIMIT 1
 ), groups AS (
 SELECT min(meta_group_id) AS grp,count(DISTINCT meta_group_id) AS n FROM hits WHERE season=s
 )
 SELECT jsonb_strip_nulls(jsonb_build_object('series',series,'year',year,'provider',provider,'id',external_id,'group',nullif(grp,'')))
 FROM chosen,groups WHERE n<=1 AND (SELECT count(DISTINCT (provider,external_id)) FROM hits)=1
$$;

CREATE OR REPLACE VIEW mymedia.catalog_card_source AS
SELECT id,library_id,series,year,season,episode,provider,external_id,
       coalesce(nullif(series,''),path) AS name,
       coalesce(nullif(meta_title,''),nullif(series,''),'') AS title,
       substring(path from '(?i)\[tmdbid=([0-9]+)\]') AS tag,
       coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
                mymedia.work_key(library_id,series,year,id)) AS identity,
       mymedia.catalog_subject(provider,external_id,meta_bangumi_id) AS subject,
       coalesce(meta_group_id,'') AS mapping,
       thumbnail,root,missing_since,held,problem<>'' AS broken,
       claim IS NOT NULL AS active,refresh_at
FROM mymedia.catalog WHERE NOT removed;


CREATE TRIGGER sync_catalog_card AFTER INSERT OR DELETE OR UPDATE OF
    library_id,series,year,season,episode,provider,external_id,metadata_extra,meta_title,meta_bangumi_id,
    meta_group_id,path,thumbnail,root,missing_since,held,problem,claim,refresh_at,removed
ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.sync_catalog_card();
CREATE OR REPLACE VIEW mymedia.metadata_checks AS
WITH items AS (
 SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,
 c.episode_air_date::text air,c.meta_episode_title title,c.meta_episode_summary summary,
 c.meta_still still,i.bangumi_episode,i.air::text expected,e.single_target,i.verified,c.note,
 coalesce(CASE WHEN c.provider='tmdb' THEN nullif(c.external_id,'') END,c.meta_tmdb_hint,substring(c.path from '(?i)\[tmdbid=([0-9]+)\]')) tag,c.library_id
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.episode_mapping e ON e.bangumi_episode=i.bangumi_episode
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('anime','tv','series') AND c.episode<>'' AND c.season<>''
), checked AS (
 SELECT id,series,season,episode,revision,bangumi_episode,mymedia.episode_targets(bangumi_episode) targets,concat_ws('、',
 CASE WHEN (note LIKE '%映射%' OR note='已采集，分集资料待自动复查') OR bangumi_episode IS NOT NULL AND ((verified IS DISTINCT FROM NULL AND single_target IS DISTINCT FROM verified) OR (single_target).kind IS DISTINCT FROM 'tv' OR (single_target).tmdb_id::text IS DISTINCT FROM tag) THEN '映射冲突' END,
 CASE WHEN expected IS NOT NULL AND expected IS DISTINCT FROM air THEN '日期不符' END,
 CASE WHEN coalesce(air,'')='' THEN '缺播出日期' END,
 CASE WHEN coalesce(title,'')='' THEN '缺标题' END,
 CASE WHEN coalesce(summary,'')='' THEN '缺简介' END,
 CASE WHEN coalesce(still,'')='' THEN '缺剧照' END,
 CASE WHEN language LIKE 'zh%' AND (concat(title,summary) ~ '[ぁ-ゖ가-힣]' OR concat(title,summary) ~ '[ァ-ヺｦ-ﾟ]{4}') THEN '非中文' END,
 CASE WHEN title<>'' AND air<>'' AND min(season) OVER w<>max(season) OVER w THEN '跨季重复' END) issues
 FROM items WINDOW w AS (PARTITION BY library_id,series,provider,external_id,air,title)
)
SELECT * FROM checked WHERE issues<>'';

CREATE OR REPLACE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce((mapped.t).season::text,season) season,coalesce((mapped.t).episode::text,episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified,e.single_target) t FROM mymedia.anime_identification i LEFT JOIN mymedia.episode_mapping e USING(bangumi_episode)
        JOIN mymedia.catalog c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND (i.verified).tmdb_id::text=card.external_id) OR (e.single_target IS DISTINCT FROM NULL
        AND (e.single_target).kind='tv' AND (e.single_target).tmdb_id::text=card.external_id AND (i.verified IS NULL OR i.verified=e.single_target))) AND coalesce(card.tag,c.meta_tmdb_hint,card.external_id)=card.external_id AND c.episode_air_date=i.air
      ) mapped ON true;

CREATE OR REPLACE VIEW mymedia.metadata_quality AS
WITH classified AS (
 SELECT q.id,q.series,q.season,q.episode,q.revision,q.bangumi_episode,q.targets,
   CASE WHEN c.meta_episode_fallback IN ('zh','ja') AND l.kind='anime' AND l.language LIKE 'zh%'
        THEN array_to_string(array_remove(string_to_array(q.issues,'、'),'非中文'),'、')
        ELSE q.issues END AS issues
 FROM mymedia.metadata_checks q JOIN mymedia.catalog c ON c.id=q.id
 JOIN mymedia.library l ON l.id=c.library_id
)
SELECT * FROM classified WHERE issues<>'';

CREATE OR REPLACE VIEW mymedia.review_file AS
 SELECT c.id,c.library_id,c.root,c.path,c.fingerprint,c.series,c.year,c.season,c.episode,c.problem,
 c.media_info,c.revision,d.digest,d.links,
 split_part(c.fingerprint,':',1)||':'||split_part(c.fingerprint,':',2) AS inode,
 split_part(c.fingerprint,':',3) AS bytes,c.probe,c.probe_extra
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.file_digest d ON d.item_id=c.id AND d.fingerprint=c.fingerprint
 WHERE NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND NOT l.retired
 AND l.kind IN ('movie','series','anime','documentary') AND c.root=ANY(l.roots)
 AND split_part(c.fingerprint,':',3) ~ '^[1-9][0-9]*$';
CREATE FUNCTION mymedia.subtitle_identity(l mymedia.library, c mymedia.catalog)
RETURNS text LANGUAGE sql STABLE STRICT PARALLEL SAFE AS $$
    SELECT encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,c.provider,c.external_id,c.year,c.season,c.episode,
        c.meta_title,c.meta_original,c.meta_date,
        ('title'=ANY(c.locked) OR c.meta_verified_title IS NOT TRUE)::text,
        ('original'=ANY(c.locked) OR c.meta_verified_original IS NOT TRUE)::text
    ]::text,'UTF8')),'hex')
$$;
DROP FUNCTION mymedia.subtitle_identity(mymedia.library,mymedia.catalog_item);

-- Insert child rows only after ON CONFLICT has resolved the permanent item id.
-- The scanner still holds the row lock from the upsert in this transaction.
CREATE FUNCTION mymedia.scan_details(lib uuid,batch jsonb) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.catalog_content t USING mymedia.catalog_item c,
        jsonb_to_recordset(batch) b(path text)
    WHERE c.library_id=lib AND c.path=b.path AND c.id=t.item_id;
    INSERT INTO mymedia.catalog_content
    SELECT r.* FROM jsonb_to_recordset(batch) b(path text,contents jsonb)
    JOIN mymedia.catalog_item c ON c.library_id=lib AND c.path=b.path,
    mymedia.content_rows(c.id,b.contents) r;
    INSERT INTO mymedia.catalog_track
    SELECT r.* FROM jsonb_to_recordset(batch) b(path text,media_info jsonb)
    JOIN mymedia.catalog_item c ON c.library_id=lib AND c.path=b.path,
    mymedia.track_rows(c.id,b.media_info->'tracks') r WHERE c.has_tracks;
END $$;

-- The catalog trigger now fires on the base table, not the projection.
CREATE OR REPLACE FUNCTION mymedia.queue_notice() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE lib text; event text; msg text;
BEGIN
 IF TG_TABLE_NAME='scan' THEN
   SELECT name,CASE WHEN NEW.status='failed' THEN '扫描失败，详情见扫描任务'
    WHEN cardinality(unavailable)>0 THEN '已跳过离线目录，已扫描 '||NEW.files||' 个文件'
    ELSE '扫描完成，共 '||NEW.files||' 个文件' END INTO lib,msg FROM mymedia.library WHERE id=NEW.library_id;
   event:=CASE WHEN NEW.status='failed' THEN '扫描失败' WHEN msg LIKE '已跳过%' THEN '部分扫描' ELSE '扫描完成' END;
 ELSIF TG_TABLE_NAME='catalog_item' THEN
   SELECT name INTO lib FROM mymedia.library WHERE id=NEW.library_id;
   event:=CASE WHEN NEW.note='未找到唯一匹配' THEN '未匹配' WHEN NEW.note LIKE '%映射%' THEN '映射冲突' ELSE '元数据采集失败' END;
   msg:=left(split_part(NEW.note,'，次日',1),240);
 ELSE
   SELECT l.name INTO lib FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id WHERE c.id=NEW.item_id;
   event:=CASE WHEN TG_TABLE_NAME='subtitle_job' THEN '字幕处理失败' ELSE '深度检查异常' END;
   msg:=CASE WHEN NEW.status='failed' THEN '任务执行失败' ELSE '发现异常，请查看深度检查记录' END;
 END IF;
 IF lib IS NOT NULL THEN
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES(event,lib,msg,now()+CASE WHEN TG_TABLE_NAME='scan' THEN interval '0' ELSE interval '15 seconds' END);
 END IF;
 RETURN NULL;
END $$;

-- Eligibility only needs the typed probe, never an aggregate of all tracks.
DROP FUNCTION mymedia.subtitle_timing(text,boolean,boolean,boolean,jsonb,text);
DROP FUNCTION mymedia.subtitle_needed(jsonb,text,boolean,boolean,boolean);
CREATE FUNCTION mymedia.subtitle_needed(info mymedia.probe, locale text, automatic boolean,
                                        review boolean, resuming boolean DEFAULT false)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT info IS DISTINCT FROM NULL
    AND CASE WHEN resuming THEN true
             WHEN (info)."subtitleTarget" IS NOT NULL THEN (info)."subtitleTarget" IS DISTINCT FROM locale
             ELSE NOT mymedia.subtitle_chinese(locale)
                  OR (coalesce((info).chinese,'')<>'yes' AND coalesce((info).sidecar,'no')<>'yes') END
    AND CASE WHEN automatic OR review THEN
                    (info)."captionReview" IS NULL
                    OR (automatic AND NOT mymedia.subtitle_chinese(locale) AND (info)."captionReview"='autoHard')
             ELSE (info)."captionReview"='missing'
                  AND (resuming OR coalesce((info).sidecar,'no')<>'unknown')
        END
$$;
CREATE FUNCTION mymedia.subtitle_timing(source text, automatic boolean, review boolean,
                                        private_item boolean, info mymedia.probe, locale text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT coalesce(source ~ '^[0-9a-f]{64}$' AND automatic AND NOT review AND NOT private_item
                 AND (info)."subtitleTarget"=locale
                 AND mymedia.subtitle_needed(info,locale,automatic,review,true),false)
$$;

-- upgrade to 30
-- collections
SET LOCAL statement_timeout='15min';
CREATE TABLE mymedia.collection_part (
    external_id text, language text, position integer CHECK(position>0),
    part text NOT NULL, title text, original_title text, released text, poster text, extra jsonb NOT NULL DEFAULT '{}',
    PRIMARY KEY(external_id,language,position),
    FOREIGN KEY(external_id,language) REFERENCES mymedia.collection_source ON DELETE CASCADE
);
CREATE FUNCTION mymedia.collection_rows(x text,l text,parts jsonb)
RETURNS SETOF mymedia.collection_part LANGUAGE sql IMMUTABLE AS $$
    SELECT x,l,n::int,v->>'key',v->>'title',v->>'originalTitle',v->>'date',v->>'poster',
        v-ARRAY['key','title','originalTitle','date','poster']
    FROM jsonb_array_elements(parts) WITH ORDINALITY t(v,n)
$$;
INSERT INTO mymedia.collection_part
SELECT r.* FROM mymedia.collection_source s, mymedia.collection_rows(s.external_id,s.language,s.parts) r;
ALTER TABLE mymedia.collection_source DROP COLUMN parts;
CREATE FUNCTION mymedia.save_collection(x text,l text,name text,image text,background text,description text,parts jsonb)
RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO mymedia.collection_source(external_id,language,title,poster,backdrop,summary)
    VALUES(x,l,name,image,background,description) ON CONFLICT(external_id,language) DO UPDATE SET
        title=excluded.title,poster=excluded.poster,backdrop=excluded.backdrop,
        summary=excluded.summary,updated=now();
    DELETE FROM mymedia.collection_part WHERE external_id=x AND language=l;
    INSERT INTO mymedia.collection_part SELECT * FROM mymedia.collection_rows(x,l,parts);
END $$;

CREATE TABLE mymedia.collection_edit (
    library_id uuid REFERENCES mymedia.collection_settings ON DELETE CASCADE,
    group_id text, title text, hidden boolean NOT NULL, custom boolean NOT NULL,
    PRIMARY KEY(library_id,group_id)
);
CREATE TABLE mymedia.collection_member (
    library_id uuid, group_id text, operation text CHECK(operation IN ('added','excluded','order')),
    position integer CHECK(position>0), part text NOT NULL,
    PRIMARY KEY(library_id,group_id,operation,position),
    FOREIGN KEY(library_id,group_id) REFERENCES mymedia.collection_edit ON DELETE CASCADE
);
CREATE INDEX member_part ON mymedia.collection_member(library_id,group_id,operation,part);
CREATE FUNCTION mymedia.replace_edits(lib uuid,edits jsonb) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.collection_edit WHERE library_id=lib;
    INSERT INTO mymedia.collection_edit
    SELECT lib,key,value->>'title',coalesce((value->>'hidden')::boolean,false),value ? 'order'
    FROM jsonb_each(edits);
    INSERT INTO mymedia.collection_member
    SELECT lib,key,op,n,part FROM jsonb_each(edits),
        unnest(ARRAY['added','excluded','order']) op,
        jsonb_array_elements_text(value->op) WITH ORDINALITY t(part,n);
END $$;
DO $$
DECLARE s record;
BEGIN
    FOR s IN SELECT * FROM mymedia.collection_settings LOOP
        PERFORM mymedia.replace_edits(s.library_id,s.edits);
    END LOOP;
END $$;
ALTER TABLE mymedia.collection_settings DROP COLUMN edits;
CREATE FUNCTION mymedia.collection_edits(lib uuid) RETURNS jsonb LANGUAGE sql STABLE AS $$
    SELECT coalesce(jsonb_object_agg(group_id,jsonb_strip_nulls(jsonb_build_object('title',title,
        'hidden',hidden))||CASE WHEN custom THEN '{"order":[]}'::jsonb ELSE '{}' END||coalesce(m.actions,'{}')),'{}')
    FROM mymedia.collection_edit e LEFT JOIN LATERAL (
        SELECT jsonb_object_agg(operation,items) actions FROM (
            SELECT operation,jsonb_agg(part ORDER BY position) items
            FROM mymedia.collection_member WHERE library_id=lib AND group_id=e.group_id GROUP BY operation
        ) parts
    ) m ON true WHERE e.library_id=lib
$$;

-- An explicit null suppresses an automatic mark. Absence allows detection.
CREATE TABLE mymedia.skip_mark (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE,version text, kind text,
    suppressed boolean NOT NULL, starts double precision, ends double precision,
    locked boolean, source text, manual_only boolean,
    PRIMARY KEY(item_id,version,kind),
    CHECK(suppressed OR (starts IS NOT NULL AND starts>=0 AND ends IS NOT NULL AND ends>starts))
);
CREATE FUNCTION mymedia.save_marks(item uuid,fp text,edits jsonb) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.skip_mark WHERE item_id=item AND version=fp;
    INSERT INTO mymedia.skip_mark
    SELECT item,fp,key,value='null'::jsonb,(value->>'start')::float8,(value->>'end')::float8,
        (value->>'locked')::boolean,value->>'source',(value->>'manual_only')::boolean
    FROM jsonb_each(edits);
END $$;
DO $$
DECLARE s record;
BEGIN
    FOR s IN SELECT * FROM mymedia.skip_marks LOOP
        PERFORM mymedia.save_marks(s.item_id,s.version,s.marks);
    END LOOP;
END $$;
DROP TABLE mymedia.skip_marks;
CREATE VIEW mymedia.skip_marks AS
SELECT item_id,version,jsonb_object_agg(kind,CASE WHEN suppressed THEN 'null'::jsonb ELSE
    jsonb_strip_nulls(jsonb_build_object('start',starts,'end',ends,'locked',locked,
        'source',source,'manual_only',manual_only)) END) marks
FROM mymedia.skip_mark GROUP BY item_id,version;

-- upgrade to 31
-- policies
SET LOCAL statement_timeout='15min';

-- Unconfigured libraries watch by default. A saved protobuf can omit false.
CREATE TYPE mymedia.scan_rules AS (
    folders text,extensions text,globs text,patterns text,"minKib" bigint,
    "minSeconds" bigint,"refreshDays" integer,watch boolean
);
CREATE FUNCTION mymedia.scan_options(v jsonb) RETURNS mymedia.scan_rules
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_populate_record(NULL::mymedia.scan_rules,
        jsonb_build_object('watch',v='{}'::jsonb)||v)
$$;
DROP TRIGGER wake_watcher ON mymedia.library;
-- Library identity, provider and RPC controls already have their own owners.
ALTER TABLE mymedia.library ADD COLUMN rule_extensions jsonb NOT NULL DEFAULT '{}';
UPDATE mymedia.library SET rule_extensions=rules-ARRAY[
    'libraryId','provider','action','after','folders','extensions','globs','patterns',
    'minKib','minSeconds','refreshDays','watch'];
ALTER TABLE mymedia.library ALTER COLUMN rules DROP DEFAULT;
ALTER TABLE mymedia.library ALTER COLUMN rules TYPE mymedia.scan_rules USING mymedia.scan_options(rules);
ALTER TABLE mymedia.library ALTER COLUMN rules SET DEFAULT mymedia.scan_options('{}');
CREATE TRIGGER wake_watcher AFTER INSERT OR DELETE OR UPDATE OF roots,rules,retired ON mymedia.library
    FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();

-- Preserve immutable retry inputs and provider responses. Queries and matching
-- operate on typed projections, including ordered target identities.
DROP INDEX mymedia.harvest_match;
CREATE FUNCTION mymedia.request_targets(v jsonb) RETURNS uuid[] LANGUAGE sql IMMUTABLE AS $$
    SELECT ARRAY(SELECT (t->>'id')::uuid FROM jsonb_array_elements(v->'targets') t)
$$;
CREATE FUNCTION mymedia.string_list(v jsonb) RETURNS text[] LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT CASE WHEN jsonb_typeof(v)='array' THEN ARRAY(SELECT jsonb_array_elements_text(v)) END
$$;
ALTER TABLE mymedia.harvest
    ADD COLUMN search_query text GENERATED ALWAYS AS (request->>'query') STORED,
    ADD COLUMN media_kind text GENERATED ALWAYS AS (request->>'kind') STORED,
    ADD COLUMN release_year integer GENERATED ALWAYS AS ((request->>'year')::integer) STORED,
    ADD COLUMN confirmed boolean GENERATED ALWAYS AS (request->>'confirmed'='true') STORED,
    ADD COLUMN source_files text[] GENERATED ALWAYS AS (mymedia.string_list(request->'source_files')) STORED,
    ADD COLUMN target_ids uuid[] GENERATED ALWAYS AS (mymedia.request_targets(request)) STORED,
    ADD COLUMN result_title text GENERATED ALWAYS AS (record->'fields'->>'title') STORED,
    ADD COLUMN work_id text GENERATED ALWAYS AS (record->>'work_id') STORED,
    ADD COLUMN original_languages text[] GENERATED ALWAYS AS (mymedia.string_list(record->'fields'->'original_languages')) STORED;
CREATE INDEX harvest_match ON mymedia.harvest(library,search_query,media_kind,created DESC)
    WHERE status='done' AND confirmed;

-- upgrade to 32
-- analysis
SET LOCAL statement_timeout='15min';
CREATE TABLE mymedia.sample_match (
    item_id uuid REFERENCES mymedia.media_sample ON DELETE CASCADE,
    position integer CHECK(position>0), peer_id uuid NOT NULL, fingerprint text NOT NULL,
    PRIMARY KEY(item_id,position)
);
-- Peers are evidence from a past version. They may have since been removed.
CREATE FUNCTION mymedia.save_matches(item uuid,peers jsonb) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.sample_match WHERE item_id=item;
    INSERT INTO mymedia.sample_match
    SELECT item,n,(v->>'id')::uuid,v->>'stamp' FROM jsonb_array_elements(peers) WITH ORDINALITY t(v,n);
END $$;
INSERT INTO mymedia.sample_match
SELECT item_id,n,(v->>'id')::uuid,v->>'stamp' FROM mymedia.media_sample,
    jsonb_array_elements(peers) WITH ORDINALITY t(v,n);
ALTER TABLE mymedia.media_sample DROP COLUMN peers;

CREATE TYPE mymedia.segment_neighbors AS (
    previous_id uuid,previous_version text,next_id uuid,next_version text
);
ALTER TABLE mymedia.segment_analysis ALTER COLUMN neighbors TYPE mymedia.segment_neighbors
    USING CASE WHEN neighbors IS NOT NULL THEN ROW((neighbors->>0)::uuid,neighbors->>1,
        (neighbors->>2)::uuid,neighbors->>3)::mymedia.segment_neighbors END;
CREATE TABLE mymedia.segment_candidate (
    item_id uuid REFERENCES mymedia.segment_analysis ON DELETE CASCADE,
    position integer CHECK(position>0),kind text NOT NULL, starts float8, ends float8,
    theme boolean,bounded boolean,manual_only boolean,protected_from float8,
    reference uuid,reference_version text,reference_episode text,
    PRIMARY KEY(item_id,position)
);
CREATE FUNCTION mymedia.segment_rows(item uuid,candidates jsonb)
RETURNS SETOF mymedia.segment_candidate LANGUAGE sql IMMUTABLE AS $$
    SELECT item,n::int,v->>'kind',(v->>'start')::float8,(v->>'end')::float8,
        (v->>'theme')::boolean,(v->>'bounded')::boolean,(v->>'manualOnly')::boolean,
        (v->>'protectedFrom')::float8,(v->>'reference')::uuid,v->>'referenceVersion',v->>'referenceEpisode'
    FROM jsonb_array_elements(candidates) WITH ORDINALITY t(v,n)
$$;
INSERT INTO mymedia.segment_candidate
SELECT r.* FROM mymedia.segment_analysis a,mymedia.segment_rows(a.item_id,a.candidates) r;
ALTER TABLE mymedia.segment_analysis DROP COLUMN candidates;
CREATE FUNCTION mymedia.clear_segment_candidates() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.segment_candidate WHERE item_id=NEW.item_id;
    RETURN NEW;
END $$;
CREATE TRIGGER clear_candidates BEFORE UPDATE OF status ON mymedia.segment_analysis
    FOR EACH ROW WHEN (NEW.status='queued' OR OLD.status='running' AND NEW.status IN ('done','failed'))
    EXECUTE FUNCTION mymedia.clear_segment_candidates();

-- Findings are one immutable, ordered probe result, read and replaced together.
CREATE TYPE mymedia.finding AS (kind text,at float8,"offsetMs" bigint,"byteOffset" bigint);
CREATE FUNCTION mymedia.findings(v jsonb) RETURNS mymedia.finding[] LANGUAGE sql IMMUTABLE AS $$
    SELECT ARRAY(SELECT f FROM jsonb_populate_recordset(NULL::mymedia.finding,v) f)
$$;
DROP TRIGGER deep_notice ON mymedia.deep_check;
ALTER TABLE mymedia.deep_check ALTER COLUMN findings DROP DEFAULT;
ALTER TABLE mymedia.deep_check ALTER COLUMN findings TYPE mymedia.finding[] USING mymedia.findings(findings);
ALTER TABLE mymedia.deep_check ALTER COLUMN findings SET DEFAULT '{}';
CREATE OR REPLACE FUNCTION mymedia.capture_background_event() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
  label text := NEW.status;
  issue boolean := NEW.status='failed';
BEGIN
  IF TG_OP='UPDATE' AND OLD.status=NEW.status AND
     (TG_TABLE_NAME<>'subtitle_job' OR
      (to_jsonb(NEW)->>'stage',to_jsonb(NEW)->>'detail') IS NOT DISTINCT FROM
      (to_jsonb(OLD)->>'stage',to_jsonb(OLD)->>'detail')) THEN
    RETURN NULL;
  END IF;
  IF TG_TABLE_NAME='subtitle_job' THEN
    label := concat_ws(' ',label,nullif(NEW.stage,''),nullif(NEW.detail,''));
  ELSIF TG_TABLE_NAME='deep_check' AND NEW.status='done' THEN
    issue := cardinality(NEW.findings)>0;
    label := label||' '||cardinality(NEW.findings)||' 项异常';
  END IF;
  INSERT INTO mymedia.event_log(category,subject,message,warning)
    VALUES(TG_ARGV[0],NEW.item_id,left(label,2048),issue);
  RETURN NULL;
END $$;
CREATE TRIGGER deep_notice AFTER UPDATE OF status ON mymedia.deep_check FOR EACH ROW
 WHEN (OLD.status<>NEW.status AND (NEW.status='failed' OR (NEW.status='done' AND cardinality(NEW.findings)>0))) EXECUTE FUNCTION mymedia.queue_notice();

-- The signed-off manifest and completion log remain recovery snapshots.
-- Never infer authorization to move/delete from the live catalog.
ALTER TABLE mymedia.file_plan
    ADD COLUMN action text GENERATED ALWAYS AS (manifest->>'action') STORED,
    ADD COLUMN plan_roots text[] GENERATED ALWAYS AS (mymedia.string_list(manifest->'roots')) STORED,
    ADD COLUMN plan_scope text GENERATED ALWAYS AS (intent->>'scope') STORED,
    ADD COLUMN target_root integer GENERATED ALWAYS AS ((intent->>'root')::integer) STORED,
    ADD COLUMN file_count integer GENERATED ALWAYS AS (jsonb_array_length(manifest->'files')) STORED,
    ADD COLUMN completed_count integer GENERATED ALWAYS AS (jsonb_array_length(completed)) STORED;
CREATE TABLE mymedia.plan_path (
    plan_id uuid REFERENCES mymedia.file_plan ON DELETE CASCADE,
    position integer CHECK(position>0), path text NOT NULL,target text,
    PRIMARY KEY(plan_id,position)
);
INSERT INTO mymedia.plan_path
SELECT id,n,v->>'path',v->>'target' FROM mymedia.file_plan,
    jsonb_array_elements(manifest->'files') WITH ORDINALITY t(v,n);
CREATE FUNCTION mymedia.index_plan_paths() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='UPDATE' THEN DELETE FROM mymedia.plan_path WHERE plan_id=NEW.id; END IF;
    INSERT INTO mymedia.plan_path
    SELECT NEW.id,n,v->>'path',v->>'target'
    FROM jsonb_array_elements(NEW.manifest->'files') WITH ORDINALITY t(v,n);
    RETURN NEW;
END $$;
CREATE TRIGGER index_plan_paths AFTER INSERT OR UPDATE OF manifest ON mymedia.file_plan
    FOR EACH ROW EXECUTE FUNCTION mymedia.index_plan_paths();
