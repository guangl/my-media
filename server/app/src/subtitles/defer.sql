-- Leave configured short retries to work_transition. After those are spent,
-- revisit missing sources at increasing intervals, even across restarts.
-- Keep the original digest so an incoming correction never replaces a user edit.
UPDATE mymedia.subtitle_job j SET
 status='queued',lease=NULL,started=NULL,updated=now(),progress=0,
 stage='',detail=$2,failures=least(j.failures,1000)+1,
 retry_at=now()+make_interval(secs=>greatest(policy.delay,{{revisit_delay}}))
FROM mymedia.work_limit policy, mymedia.catalog_item c, mymedia.library l
WHERE policy.kind='subtitle' AND j.failures>=policy.retries
  AND j.lease=$1::uuid AND j.status='running' AND {{retry_fill}}
  AND c.id=j.item_id AND c.library_id=l.id AND j.language=l.language
  AND j.version=c.fingerprint AND c.path=$4 AND c.root=$5
  AND NOT l.retired AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL
  AND NOT c.root=ANY(l.unavailable) AND c.root=ANY(l.roots)
  AND c.problem='' AND c.note<>{{pending_intake}}
  AND ({{private|c}})=$6
  AND (CASE WHEN j.timing_source IS NOT NULL THEN
         {{timing|j.timing_source|true|false|$6|c.probe|l.language}}
       ELSE {{needed|c.probe|l.language|true|false}} END)
