WITH anchor AS (
 SELECT library_id,series,year,season FROM mymedia.review_file WHERE id=$1::uuid AND revision=$2
), available AS MATERIALIZED (
 SELECT f.id,f.episode,f.fingerprint,f.media_info->'segments' marks FROM mymedia.review_file f JOIN anchor USING(library_id,series,year,season)
 WHERE f.episode ~ '^[0-9]{1,9}$'
), episodes AS (
 SELECT DISTINCT ON (episode::int) id,episode::int number,fingerprint FROM available ORDER BY episode::int,id
), peers AS (
 SELECT number,coalesce(lead(id) OVER w,lag(id) OVER w) peer,
  jsonb_build_array(lag(id) OVER w,lag(fingerprint) OVER w,lead(id) OVER w,lead(fingerprint) OVER w) neighbors
 FROM episodes WINDOW w AS (ORDER BY number)
)
INSERT INTO mymedia.segment_analysis(item_id,version,peer_id,peer_version,status,neighbors)
SELECT a.id,a.fingerprint,b.id,b.fingerprint,'queued',p.neighbors
FROM available a JOIN peers p ON a.episode::int=p.number JOIN available b ON b.id=p.peer
WHERE NOT $3 OR (NOT coalesce(a.marks ?& ARRAY['op','ed','recap','preview'],false) AND NOT EXISTS (
 SELECT FROM mymedia.segment_analysis s JOIN available old ON old.id=s.peer_id
 WHERE s.item_id=a.id AND s.version=a.fingerprint AND s.peer_version=old.fingerprint AND s.neighbors=p.neighbors
))
ORDER BY a.id
ON CONFLICT(item_id) DO UPDATE SET version=excluded.version,peer_id=excluded.peer_id,
 peer_version=excluded.peer_version,neighbors=excluded.neighbors,status='queued',updated=now(),lease=NULL,candidates='[]'
WHERE (NOT $3 AND mymedia.segment_analysis.status NOT IN ('queued','running','paused'))
 OR mymedia.segment_analysis.version<>excluded.version OR mymedia.segment_analysis.peer_version<>excluded.peer_version
 OR ($3 AND mymedia.segment_analysis.neighbors IS DISTINCT FROM excluded.neighbors AND mymedia.segment_analysis.status='done')
