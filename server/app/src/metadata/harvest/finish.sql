UPDATE mymedia.harvest SET
 status=CASE WHEN $3='failed' AND failures<w.retries THEN 'queued' ELSE $3 END,
 failures=failures+($3='failed')::int,
 output=CASE WHEN has_export THEN $6 ELSE '' END,
 due=CASE WHEN $3='failed' THEN now()+make_interval(secs=>w.delay) ELSE now() END,claim=NULL,finished=now(),
 note=coalesce($4,''),work_id=$5
FROM mymedia.work_limit w WHERE w.kind='metadata' AND id=$2::uuid AND claim=($1)::uuid
