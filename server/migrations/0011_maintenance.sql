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
