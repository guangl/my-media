SELECT b.id, b.item_id AS "itemId", b.start_seconds AS start, b.end_seconds AS end, b.name, b.note,
 b.revision, coalesce(nullif(c.meta_title,''),c.series)
   || CASE WHEN c.episode<>'' THEN ' S'||coalesce(nullif(c.season,''),'1')||'E'||c.episode ELSE '' END AS title
FROM mymedia.bookmark b
JOIN mymedia.catalog_item c ON c.id=b.item_id AND NOT c.removed
WHERE NOT b.removed AND ($1='' OR mymedia.cut_key(c.library_id,c.path,c.manual_cut)=(
    SELECT mymedia.cut_key(library_id,path,manual_cut) FROM mymedia.catalog_item
    WHERE id=nullif($1,'')::uuid AND NOT removed))
AND ($2='' OR (b.created,b.id)<(
    SELECT created,id FROM mymedia.bookmark WHERE id=nullif($2,'')::uuid))
ORDER BY b.created DESC,b.id DESC LIMIT 51
