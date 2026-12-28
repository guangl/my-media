WITH duplicates AS (
 SELECT library_id,sum(n-1) extra FROM (
   SELECT f.library_id,d.digest,count(*) n FROM mymedia.file_digest d
   CROSS JOIN LATERAL (SELECT library_id FROM mymedia.review_file WHERE id=d.item_id AND digest=d.digest LIMIT 1) f
   WHERE d.digest IS NOT NULL GROUP BY f.library_id,d.digest HAVING count(*)>1
 ) d GROUP BY library_id
)
SELECT l.id,l.name,l.kind,coalesce(d.extra,0) AS duplicates,cardinality(l.unavailable) AS offline
FROM mymedia.library l LEFT JOIN duplicates d ON d.library_id=l.id
WHERE NOT retired ORDER BY l.name
