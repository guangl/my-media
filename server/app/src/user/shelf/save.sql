WITH incoming(item_id,position) AS (VALUES ($7::uuid, $8::integer))
INSERT INTO mymedia.playlist AS p(id,title,summary,cover_id,pinned)
SELECT $1::uuid,$3::text,$4::text,NULLIF($5,'')::uuid,$6::boolean
WHERE ($2::integer=0 OR EXISTS(SELECT FROM mymedia.playlist WHERE id=$1::uuid))
  AND NOT EXISTS(SELECT FROM incoming i LEFT JOIN mymedia.catalog_item c ON c.id=i.item_id WHERE c.id IS NULL)
ON CONFLICT(id) DO UPDATE SET title=excluded.title,summary=excluded.summary,
 cover_id=excluded.cover_id,pinned=excluded.pinned,updated=now(),
 current_id=CASE WHEN EXISTS(SELECT FROM incoming WHERE item_id=p.current_id) THEN p.current_id END,
 revision=$2::integer+1
WHERE NOT p.deleted AND p.revision=$2::integer
