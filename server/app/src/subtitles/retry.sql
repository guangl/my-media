-- BUSY is an explicit transient HTTP refusal, never an ambiguous timed-out POST.
-- Give automatic fills a bounded recovery window when generic retries are off.
-- An explicit retry count is already handled by the work_transition trigger.
UPDATE mymedia.subtitle_job j SET status='queued',lease=NULL,updated=now(),
 stage='',detail='翻译服务暂不可用，等待自动重试',failures=j.failures+1,
 retry_at=now()+make_interval(secs=>policy.delay)
FROM mymedia.work_limit policy
WHERE policy.kind='subtitle' AND policy.retries=0 AND j.failures<2
 AND j.lease=$1::uuid AND j.status='running' AND j.auto_fill AND NOT j.review
