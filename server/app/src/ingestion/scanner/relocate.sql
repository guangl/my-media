-- The following batch upsert validates the lease and publishes the revision
-- in this same transaction. Preserve the item's id, locks and edition.
WITH moved AS (
 UPDATE mymedia.catalog_item SET path=$3
 WHERE library_id=$1::uuid AND path=$2 AND fingerprint IN ($4,$4||':stale') AND NOT removed
 RETURNING id, mymedia.cut_key(library_id,$2,manual_cut) AS old_key,
               mymedia.cut_key(library_id,$3,manual_cut) AS new_key
), sessions AS (
 UPDATE mymedia.play_session s SET watch_key=m.new_key
 FROM moved m WHERE s.item_id=m.id AND s.watch_key=m.old_key
), progress AS (
 UPDATE mymedia.resume r SET watch_key=m.new_key
 FROM moved m WHERE m.old_key<>m.new_key AND r.item_id=m.id AND r.watch_key=m.old_key
 AND NOT EXISTS (SELECT 1 FROM mymedia.resume WHERE watch_key=m.new_key)
 AND NOT EXISTS (SELECT 1 FROM mymedia.catalog_item c WHERE c.id<>m.id
   AND NOT removed AND mymedia.cut_key(c.library_id,c.path,c.manual_cut)=m.old_key)
)
UPDATE mymedia.media_file f SET path=$3 FROM mymedia.edition e, moved m
WHERE f.edition_id=e.id AND e.media_id=m.id AND f.path=$2
