-- Rebind a shared snapshot when only its last-played file moved away.
WITH moved AS (
 SELECT * FROM jsonb_to_recordset($1::jsonb) x(id uuid,key text)
), remaining AS (
 SELECT m.id,m.key,(SELECT id FROM mymedia.catalog c
   WHERE mymedia.cut_key(c.library_id,c.path,c.manual_cut)=m.key
   ORDER BY removed,held,id LIMIT 1) sibling
 FROM moved m
), rebound AS (
 UPDATE mymedia.resume r SET item_id=m.sibling,session=NULL FROM remaining m
 WHERE r.watch_key=m.key AND r.item_id=m.id AND m.sibling IS NOT NULL
)
DELETE FROM mymedia.resume r USING remaining m WHERE r.watch_key=m.key AND m.sibling IS NULL
