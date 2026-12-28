-- Read the current catalog only when the earlier subtitle sources ran out.
-- Never use the scanner's series (which can be a local file stem) or a
-- manually supplied title. The guard excludes artwork, notes and revisions.
SELECT json_build_object(
 'pending',CASE
    WHEN c.provider<>'local' AND c.claim IS NOT NULL AND c.claimed_until>now() THEN 'running'
    WHEN c.provider<>'local' AND c.refresh_at<=now() AND c.refresh_failures=0
      AND c.refresh_hold IS NULL AND mymedia.in_window('metadata')
      AND EXISTS (SELECT FROM mymedia.work_limit WHERE kind='metadata' AND slots>0) THEN 'queued'
 END,
 'metadata',CASE WHEN c.provider IN ('tmdb','tvmaze','wikidata','bangumi','imdb')
    AND c.external_id<>'' AND c.refreshed_at IS NOT NULL AND c.refresh_failures=0
    AND c.note IN ('已采集','已采集，部分资料待翻译','已采集，分集资料待补全')
    AND NOT ('title'=ANY(c.locked)) AND c.fields->'_verifiedTitle'='true'::jsonb
    AND jsonb_typeof(c.fields->'title')='string' AND btrim(c.fields->>'title')<>''
    AND (c.year ~ '^[0-9]{4}$' OR (c.year='' AND c.fields->>'date' ~ '^[0-9]{4}(-|$)'))
    AND (c.year='' OR coalesce(c.fields->>'date','')='' OR left(c.fields->>'date',4)=c.year)
 THEN json_build_object(
   'kind',l.kind,'provider',c.provider,'external_id',c.external_id,
   'series',c.fields->>'title',
   'original',CASE WHEN NOT ('original'=ANY(c.locked)) AND c.fields->'_verifiedOriginal'='true'::jsonb
                        AND jsonb_typeof(c.fields->'original')='string' AND btrim(c.fields->>'original')<>''
                   THEN c.fields->>'original' ELSE '' END,
   'year',coalesce(nullif(c.year,''),left(c.fields->>'date',4))::integer,
   'season',CASE WHEN c.season ~ '^[0-9]{1,3}$' THEN c.season::integer WHEN c.season='' THEN 0 ELSE -1 END,
   'episode',CASE WHEN c.episode ~ '^[0-9]{1,4}$' THEN c.episode::integer WHEN c.episode='' THEN 0 ELSE -1 END,
   'guard',mymedia.subtitle_identity(l,c))
 END)::text data
FROM mymedia.subtitle_job j JOIN mymedia.catalog c ON c.id=j.item_id
JOIN mymedia.library l ON l.id=c.library_id
WHERE j.lease=$1::uuid AND j.status='running' AND NOT j.review AND j.item_id=$2::uuid
  AND j.version=$3 AND c.fingerprint=j.version AND c.path=$4 AND c.root=$5
  AND j.language=$6 AND l.language=j.language AND l.kind=$7
  AND l.provider<>'av' AND c.provider<>'av' AND NOT l.retired
  AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
  AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable) AND c.note<>'等待入库整理'
