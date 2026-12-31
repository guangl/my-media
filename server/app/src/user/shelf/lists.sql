SELECT p.id,p.title,p.summary,coalesce(p.cover_id::text,'') AS "coverId",i.item_id,
       coalesce(p.current_id::text,'') AS "currentId",p.revision,p.pinned
FROM mymedia.playlist p LEFT JOIN mymedia.playlist_item i ON i.playlist_id=p.id
WHERE NOT p.deleted ORDER BY p.pinned DESC,p.updated DESC,p.id,i.position
