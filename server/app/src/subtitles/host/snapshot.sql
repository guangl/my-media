-- Read the current catalog only when the earlier subtitle sources ran out.
-- Never use the scanner's series (which can be a local file stem) or a
-- manually supplied title. The guard excludes artwork, notes and revisions.
SELECT CASE
    WHEN c.provider<>'local' AND c.claim IS NOT NULL AND c.claimed_until>now() THEN 'running'
    WHEN c.provider<>'local' AND c.refresh_at<=now() AND c.refresh_failures=0
      AND c.refresh_hold IS NULL AND mymedia.in_window('metadata')
      AND EXISTS (SELECT FROM mymedia.work_limit WHERE kind='metadata' AND slots>0) THEN 'queued'
 END AS pending,
 {{public_identity}} AS eligible,
   l.kind,c.provider,c.external_id,
   c.meta_title AS series,
   CASE WHEN {{original}} THEN c.meta_original ELSE '' END AS original,
   c.year,c.meta_date AS date,c.season,c.episode,
   {{reservation|c}} AS guard
FROM mymedia.subtitle_job j JOIN mymedia.catalog_item c ON c.id=j.item_id
JOIN mymedia.library l ON l.id=c.library_id
WHERE j.lease=$1::uuid AND j.status='running' AND NOT j.review AND j.item_id=$2::uuid
  AND j.version=$3 AND c.fingerprint=j.version AND c.path=$4 AND c.root=$5
  AND j.language=$6 AND l.language=j.language AND l.kind=$7
  AND NOT {{private|c}} AND NOT l.retired
  AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
  AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable) AND c.note<>{{pending_intake}}
