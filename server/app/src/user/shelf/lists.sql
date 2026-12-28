SELECT id,title,summary,coalesce(cover_id::text,'') AS "coverId",items,
       coalesce(current_id::text,'') AS "currentId",revision,pinned
FROM mymedia.playlist WHERE NOT deleted
ORDER BY pinned DESC,updated DESC,id
