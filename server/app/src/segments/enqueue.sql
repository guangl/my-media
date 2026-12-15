WITH anchor AS (
 SELECT library_id,series,year,season FROM mymedia.review_file WHERE id=$1::uuid AND revision=$2
), available AS MATERIALIZED (
 SELECT f.id,f.episode,f.fingerprint FROM mymedia.review_file f JOIN anchor USING(library_id,series,year,season)
 WHERE f.episode ~ '^[0-9]{1,9}$'
), episodes AS (
 SELECT DISTINCT ON (episode::int) id,episode::int number FROM available ORDER BY episode::int,id
), peers AS (
 SELECT number,coalesce(lead(id) OVER w,lag(id) OVER w) peer FROM episodes WINDOW w AS (ORDER BY number)
)
INSERT INTO mymedia.segment_analysis(item_id,version,peer_id,peer_version,status)
SELECT a.id,a.fingerprint,b.id,b.fingerprint,'queued'
FROM available a JOIN peers p ON a.episode::int=p.number JOIN available b ON b.id=p.peer ORDER BY a.id
ON CONFLICT(item_id) DO UPDATE SET version=excluded.version,peer_id=excluded.peer_id,
 peer_version=excluded.peer_version,status='queued',updated=now(),lease=NULL,candidates='[]'
WHERE mymedia.segment_analysis.status NOT IN ('queued','running','paused')
 OR mymedia.segment_analysis.version<>excluded.version OR mymedia.segment_analysis.peer_version<>excluded.peer_version
