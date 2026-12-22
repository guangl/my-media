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
