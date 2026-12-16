WITH target AS (
 SELECT member,title FROM mymedia.work_files f JOIN LATERAL (
   SELECT coalesce(nullif(c.fields->>'title',''),nullif(c.series,''),c.path) title
   FROM mymedia.catalog c WHERE c.id=f.id
 ) t ON true WHERE f.id=$1::uuid
), created AS (
 INSERT INTO mymedia.work AS w(match_key,title)
 SELECT CASE WHEN $2='separate' THEN 'single/'||member ELSE 'title/'||lower($3) END,
   CASE WHEN $2='separate' THEN title ELSE $3 END FROM target
 WHERE $2 IN ('separate','assign')
 ON CONFLICT(match_key) DO UPDATE SET title=w.title RETURNING id
), destination AS (
 SELECT id FROM created
 UNION ALL SELECT id FROM mymedia.work WHERE $2='join' AND id=nullif($4,'')::uuid
), cleared AS (
 DELETE FROM mymedia.work_group_override WHERE ($2='reset' OR EXISTS(SELECT FROM destination)) AND identity IN (
   SELECT identity FROM mymedia.work_files WHERE member IN (SELECT member FROM target))
), reset AS (
 DELETE FROM mymedia.work_binding WHERE $2='reset' AND member IN (SELECT member FROM target)
 RETURNING member
), assigned AS (
 UPDATE mymedia.work_binding b SET work_id=d.id,manual=true
 FROM destination d,target t WHERE b.member=t.member RETURNING b.member
)
INSERT INTO mymedia.work_changes
SELECT txid_current() WHERE EXISTS(SELECT FROM reset) OR EXISTS(SELECT FROM assigned)
ON CONFLICT DO NOTHING
