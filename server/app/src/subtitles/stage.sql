-- Revalidate before each batch, including a retry after a bridge refusal.
-- A revoked lease or a manual pause always belongs to the new owner.
WITH checked AS (
 SELECT j.item_id,l.language,
   {{reset_source}} AS reset_source,
   {{state}} AS state
 FROM mymedia.subtitle_job j JOIN mymedia.catalog_item c ON c.id=j.item_id
 JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.review_file f ON f.id=c.id
 WHERE j.item_id=$13::uuid AND j.status='running' AND j.lease=$1::uuid
 FOR UPDATE OF j
)
UPDATE mymedia.subtitle_job j SET updated=now(),status=checked.state,
 timing_source=CASE WHEN NOT checked.reset_source THEN j.timing_source END,
 digest=CASE WHEN NOT checked.reset_source THEN j.digest END,
 review=CASE WHEN checked.reset_source AND checked.state='queued' AND j.auto_fill
             THEN {{chinese|checked.language}} ELSE j.review END,
 lease=CASE WHEN checked.state='running' THEN j.lease END,
 stage=CASE WHEN checked.state='running' THEN $2 ELSE '' END,
 progress=CASE WHEN checked.state='running' THEN $3 ELSE 0 END,
 detail={{stage_detail}}
FROM checked WHERE checked.item_id=j.item_id
RETURNING j.status AS data
