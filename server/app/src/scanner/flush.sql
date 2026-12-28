WITH valid AS (
    SELECT s.id,l.provider,l.kind,s.trigger_kind FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
    WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
    AND l.rules_version=$6 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
)
INSERT INTO mymedia.catalog AS c(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,refresh_at,note,contents,media_info,fields)
SELECT $3::uuid,$4,x.path,x.fp,coalesce(m.work->>'series',prior.series,x.title),x.season,x.episode,coalesce(nullif(m.work->>'year',''),x.year),x.info,x.problem,CASE WHEN x.numbered THEN 'av' ELSE v.provider END,
    CASE WHEN x.problem='' AND v.kind NOT IN ('music','novel','comic') THEN now() END,
    CASE WHEN $7 AND v.trigger_kind IN ('event','reconcile','cron') AND x.problem='' AND v.kind IN ('movie','series','anime','documentary')
      AND (v.kind='movie' OR x.episode<>'' OR v.kind='documentary') AND x.title<>''
      AND x.path !~* '/(BDMV|VIDEO_TS)/' AND x.path !~* '\.m3u8?$'
      AND NOT EXISTS(SELECT FROM mymedia.organize_rule WHERE library_id=$3::uuid)
      AND NOT EXISTS(SELECT FROM mymedia.library other,unnest(other.roots) r WHERE NOT other.retired AND other.id<>$3::uuid AND starts_with(x.path,r||'/'))
      THEN '等待入库整理' ELSE '' END,x.contents,x.media_info,
    CASE WHEN m.work IS NULL THEN '{}'::jsonb ELSE jsonb_strip_nulls(jsonb_build_object(
        '_remember',m.work,'_releaseName',x.title,'groupId',m.work->>'group',
        '_tmdbHint',CASE WHEN m.work->>'provider'='tmdb' THEN m.work->>'id' END)) END
FROM valid v CROSS JOIN jsonb_to_recordset($5::jsonb) AS x(numbered boolean,path text,fp text,title text,season text,episode text,year text,info text,problem text,contents jsonb,media_info jsonb)
CROSS JOIN LATERAL (SELECT CASE WHEN v.provider IN ('auto','tmdb','tvmaze','bangumi')
 AND x.problem='' AND NOT coalesce(x.numbered,false) AND x.path !~* '\[(tmdb|bangumi)id='
 AND NOT EXISTS(SELECT FROM mymedia.catalog old WHERE old.library_id=$3::uuid AND old.path=x.path)
 THEN mymedia.remember_work($3::uuid,v.provider,x.title,x.year,x.season,x.episode<>'') END AS work OFFSET 0) m
-- Older scans retained full-width punctuation. Episode navigation also matches
-- the exact series string, so keep the unique spelling for this tagged work.
CROSS JOIN LATERAL (SELECT CASE WHEN x.episode<>'' AND x.path ~* '\[tmdbid=[0-9]+\]'
 AND NOT EXISTS(SELECT FROM mymedia.catalog old WHERE old.library_id=$3::uuid AND old.path=x.path)
 THEN (SELECT min(s.series) FROM mymedia.catalog s
       WHERE s.library_id=$3::uuid AND NOT s.removed AND s.missing_since IS NULL
       AND coalesce(s.library_id::text||'/tmdb-'||substring(s.path from '(?i)\[tmdbid=([0-9]+)\]'),
                    mymedia.work_key(s.library_id,s.series,s.year,s.id))
           =$3::uuid::text||'/tmdb-'||substring(x.path from '(?i)\[tmdbid=([0-9]+)\]')
       AND s.episode<>'' AND s.year=x.year AND normalize(s.series,NFKC)=normalize(x.title,NFKC)
       HAVING count(DISTINCT s.series)=1) END AS series OFFSET 0) prior
ON CONFLICT(library_id,path) DO UPDATE SET
    media_info=CASE WHEN c.fingerprint=excluded.fingerprint
        THEN excluded.media_info||jsonb_strip_nulls(jsonb_build_object(
           'captionReview',c.media_info->'captionReview',
           'generatedSubtitle',c.media_info->'generatedSubtitle'))
        ELSE excluded.media_info END,contents=excluded.contents,fingerprint=excluded.fingerprint,technical=excluded.technical,
    series=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'series'=ANY(c.locked) THEN excluded.series ELSE c.series END,
    season=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'season'=ANY(c.locked) THEN excluded.season ELSE c.season END,
    episode=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'episode'=ANY(c.locked) THEN excluded.episode ELSE c.episode END,
    year=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'year'=ANY(c.locked) THEN excluded.year ELSE c.year END,
    root=excluded.root,problem=excluded.problem,removed=false,missing_since=NULL,held=false,
    -- Backfilling an unchanged file must not disturb metadata work or its revision.
    (claim,refresh_at,note,thumbnail,revision)=(
      SELECT CASE WHEN backfill THEN c.claim END,
             CASE WHEN backfill THEN c.refresh_at ELSE excluded.refresh_at END,
             CASE WHEN backfill THEN c.note ELSE '' END,
             CASE WHEN backfill THEN c.thumbnail ELSE '' END,
             CASE WHEN backfill THEN c.revision ELSE c.revision+1 END
      FROM (SELECT (c.media_info IS NULL OR c.problem='') AND c.fingerprint=excluded.fingerprint
              AND c.problem=excluded.problem AND NOT c.removed AND NOT c.held
              AND c.missing_since IS NULL AS backfill) flags)
