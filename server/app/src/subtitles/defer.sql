-- Leave configured short retries to work_transition. After those are spent,
-- revisit missing sources at increasing intervals, even across restarts.
-- Keep the original digest so an incoming correction never replaces a user edit.
UPDATE mymedia.subtitle_job j SET
 status='queued',lease=NULL,started=NULL,updated=now(),progress=0,
 stage='',detail=$2,failures=least(j.failures,1000)+1,
 retry_at=now()+make_interval(secs=>greatest(policy.delay,least(21600,
    900 * (1 << least(5,greatest(0,j.failures -
      CASE WHEN $3 AND policy.retries=0 THEN 2 ELSE policy.retries END))))))
FROM mymedia.work_limit policy, mymedia.catalog c, mymedia.library l
WHERE policy.kind='subtitle' AND j.failures>=policy.retries
  AND j.lease=$1::uuid AND j.status='running' AND j.auto_fill AND NOT j.review
  AND c.id=j.item_id AND c.library_id=l.id AND j.language=l.language
  AND j.version=c.fingerprint AND c.path=$4 AND c.root=$5
  AND NOT l.retired AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL
  AND NOT c.root=ANY(l.unavailable) AND c.root=ANY(l.roots)
  AND c.problem='' AND c.note<>'等待入库整理'
  AND (l.provider='av' OR c.provider='av' OR c.root LIKE '%/.private-video')=$6
  AND (CASE WHEN j.timing_source IS NOT NULL THEN
         mymedia.subtitle_timing(j.timing_source,true,false,$6,c.media_info,l.language)
       ELSE mymedia.subtitle_needed(c.media_info,l.language,true,false) END)
