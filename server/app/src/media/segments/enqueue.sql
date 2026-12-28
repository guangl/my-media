WITH anchor AS (
 SELECT library_id,series,year,season FROM mymedia.review_file WHERE id=$1::uuid AND revision=$2
), available AS MATERIALIZED (
 SELECT f.id,f.episode,f.fingerprint,(SELECT count(*) FROM mymedia.detected_segment d WHERE d.item_id=f.id) AS marks FROM mymedia.review_file f JOIN anchor USING(library_id,series,year,season)
 WHERE f.episode ~ '^[0-9]{1,9}$'
), episodes AS (
 SELECT DISTINCT ON (episode::int) id,episode::int number,fingerprint FROM available ORDER BY episode::int,id
), peers AS (
 SELECT number,coalesce(lead(id) OVER w,lag(id) OVER w) peer,
  lag(id) OVER w AS previous_id,lag(fingerprint) OVER w AS previous_version,
  lead(id) OVER w AS next_id,lead(fingerprint) OVER w AS next_version
 FROM episodes WINDOW w AS (ORDER BY number)
)
INSERT INTO mymedia.segment_analysis(item_id,version,peer_id,peer_version,status,previous_id,previous_version,next_id,next_version)
SELECT a.id,a.fingerprint,b.id,b.fingerprint,'queued',p.previous_id,p.previous_version,p.next_id,p.next_version
FROM available a JOIN peers p ON a.episode::int=p.number JOIN available b ON b.id=p.peer
WHERE NOT $3 OR (a.marks<4 AND NOT EXISTS (
 SELECT FROM mymedia.segment_analysis s JOIN available old ON old.id=s.peer_id
 WHERE s.item_id=a.id AND s.version=a.fingerprint AND s.peer_version=old.fingerprint AND s.previous_id IS NOT DISTINCT FROM p.previous_id
   AND s.previous_version IS NOT DISTINCT FROM p.previous_version
   AND s.next_id IS NOT DISTINCT FROM p.next_id AND s.next_version IS NOT DISTINCT FROM p.next_version
))
ORDER BY a.id
ON CONFLICT(item_id) DO UPDATE SET version=excluded.version,peer_id=excluded.peer_id,
 peer_version=excluded.peer_version,previous_id=excluded.previous_id,previous_version=excluded.previous_version,
 next_id=excluded.next_id,next_version=excluded.next_version,status='queued',updated=now(),lease=NULL
WHERE (NOT $3 AND mymedia.segment_analysis.status NOT IN ('queued','running','paused'))
 OR mymedia.segment_analysis.version<>excluded.version OR mymedia.segment_analysis.peer_version<>excluded.peer_version
 OR ($3 AND (mymedia.segment_analysis.previous_id IS DISTINCT FROM excluded.previous_id
    OR mymedia.segment_analysis.previous_version IS DISTINCT FROM excluded.previous_version
    OR mymedia.segment_analysis.next_id IS DISTINCT FROM excluded.next_id
    OR mymedia.segment_analysis.next_version IS DISTINCT FROM excluded.next_version) AND mymedia.segment_analysis.status='done')
