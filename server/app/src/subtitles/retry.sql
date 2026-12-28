-- BUSY is an explicit transient HTTP refusal, never an ambiguous timed-out POST.
-- Give automatic fills a bounded recovery window when generic retries are off.
-- An explicit retry count is already handled by the work_transition trigger.
UPDATE mymedia.subtitle_job j SET status='queued',lease=NULL,updated=now(),
 stage='',detail={{busy_detail}},failures=j.failures+1,
 retry_at=now()+make_interval(secs=>policy.delay)
FROM mymedia.work_limit policy
WHERE policy.kind='subtitle' AND {{busy_retry}}
 AND j.lease=$1::uuid AND j.status='running'
