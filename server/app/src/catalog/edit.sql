-- Only pure refresh requests may supply identity guards. PostgreSQL pads the
-- optional arrays with NULL for callers requiring exact revision equality.
WITH selected AS (
  SELECT c.* FROM mymedia.catalog c JOIN mymedia.library lib ON lib.id=c.library_id JOIN unnest($2::text[],$3::text[],$10::text[],$11::text[],$12::text[],$13::text[])
    v(id,rev,path,work_key,season,episode) ON c.id=v.id::uuid
  AND CASE WHEN v.path IS NULL THEN c.revision=v.rev::bigint
    ELSE c.revision>=v.rev::bigint AND c.path=v.path AND c.season=v.season AND c.episode=v.episode
      AND mymedia.work_key(c.library_id,c.series,c.year,c.id)=v.work_key END
  WHERE c.library_id=$1::uuid AND NOT c.removed AND (lib.kind NOT IN ('music','novel','comic') OR $5 IN ('edit','confirm','recheck')) ORDER BY c.id FOR UPDATE OF c
), targets AS (
  SELECT c.id FROM mymedia.catalog c JOIN selected s ON
  (c.id=s.id OR ($4 IN ('series','season') AND c.series=s.series AND c.year=s.year AND ($4='series' OR c.season=s.season)))
  WHERE c.library_id=$1::uuid AND NOT c.removed
) UPDATE mymedia.catalog c SET
  revision=revision+1,claim=NULL,claimed_until=NULL,note='',
  fields=((CASE WHEN $5='match' AND (provider<>$6 OR external_id<>$7) THEN
     COALESCE((SELECT jsonb_object_agg(key,value) FROM jsonb_each(fields) WHERE key=ANY(locked)),'{}'::jsonb)
     WHEN $8::jsonb ?| ARRAY['summary','episodeSummary'] THEN (
       -- Only new prose loses its attribution. Preserve unchanged text and unrelated translations.
       SELECT coalesce(jsonb_object_agg(k,CASE WHEN k IN ('_machine','_machineSource','_machineTarget')
          AND jsonb_typeof(v)='object' THEN v-edited ELSE v END),'{}'::jsonb)
       FROM jsonb_each(fields) AS old(k,v),
         (SELECT ARRAY(SELECT key FROM jsonb_each($8::jsonb)
            WHERE key IN ('summary','episodeSummary') AND value IS DISTINCT FROM c.fields->key) AS edited) changes
       WHERE NOT (k='_summarySource' AND 'summary'=ANY(edited))
         AND NOT (k='_episodeSummarySource' AND 'episodeSummary'=ANY(edited)))
     ELSE fields END)||$8::jsonb) -
     -- Edits and unlocking an existing lock both need fresh provider evidence.
     ARRAY(SELECT marker
       FROM (VALUES ('title','_verifiedTitle'),('original','_verifiedOriginal')) AS names(key,marker)
       WHERE ($8::jsonb ? key AND $8::jsonb->key IS DISTINCT FROM c.fields->key)
          OR (key=ANY(c.locked) AND key=ANY($9::text[]))),
  locked=ARRAY(SELECT DISTINCT k FROM unnest(locked||ARRAY(SELECT jsonb_object_keys($8::jsonb))) k WHERE k<>ALL($9::text[])),
  series=COALESCE($8::jsonb->>'series',series),season=COALESCE($8::jsonb->>'season',season),episode=COALESCE($8::jsonb->>'episode',episode),
  provider=CASE WHEN $5='match' THEN $6 ELSE provider END,
  external_id=CASE WHEN $5='match' THEN $7 ELSE external_id END,
  force_refresh=$5 IN ('match','refresh'),
  removed=$5='confirm',fingerprint=CASE WHEN $5='recheck' AND fingerprint NOT LIKE '%:kind'
    THEN split_part(fingerprint,':',1)||':recheck' ELSE fingerprint END,
  refresh_at=CASE WHEN library_id IN (SELECT id FROM mymedia.library WHERE kind IN ('music','novel','comic')) OR $5 IN ('confirm','recheck') THEN NULL WHEN problem='' THEN now() ELSE refresh_at END
WHERE id IN (SELECT id FROM targets)
  AND ($5<>'confirm' OR (held AND missing_since IS NOT NULL))
