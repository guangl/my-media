WITH incoming AS (
 SELECT $1::uuid AS id,$3::text AS title,$4::text AS summary,NULLIF($5,'')::uuid AS cover_id,
 $6::text[]::uuid[] AS items,$7::bool AS pinned
 WHERE (SELECT count(*) FROM mymedia.catalog_item WHERE id=ANY($6::text[]::uuid[]))=cardinality($6::text[])
)
INSERT INTO mymedia.playlist AS p(id,title,summary,cover_id,items,pinned)
SELECT * FROM incoming WHERE $2=0 OR EXISTS(SELECT 1 FROM mymedia.playlist WHERE id=$1::uuid)
ON CONFLICT(id) DO UPDATE SET title=excluded.title,summary=excluded.summary,items=excluded.items,
 cover_id=excluded.cover_id,pinned=excluded.pinned,updated=now(),
 current_id=CASE WHEN p.current_id=ANY(excluded.items) THEN p.current_id END,
 revision=$2+1
WHERE NOT p.deleted AND (p.revision=$2 OR
 (p.revision=$2+1 AND (p.title,p.summary,p.cover_id,p.items,p.pinned) IS NOT DISTINCT FROM
 (excluded.title,excluded.summary,excluded.cover_id,excluded.items,excluded.pinned)))
