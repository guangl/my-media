WITH ignored AS (
 SELECT series,year FROM mymedia.duplicate_ignore WHERE library_id=$1::uuid
), records AS MATERIALIZED (
 SELECT r.*,s.item_id IS NOT NULL sampled,s.item_id IS NOT NULL AND NOT EXISTS(SELECT FROM mymedia.sample_slice ss WHERE ss.item_id=s.item_id) failed,
   c.manual_cut, c.has_tracks, i.series IS NOT NULL muted,
   d.allocated::text AS disk_bytes
 FROM mymedia.review_file r JOIN mymedia.catalog_item c ON c.id=r.id
 LEFT JOIN mymedia.file_digest d ON d.item_id=r.id AND d.fingerprint=r.fingerprint
 LEFT JOIN mymedia.media_sample s ON s.item_id=r.id AND s.fingerprint=r.fingerprint
 LEFT JOIN ignored i ON i.series=r.series AND i.year=r.year
 WHERE r.library_id=$1::uuid
), candidates AS (
 SELECT 'exact' kind,@{exact_key} label,array_agg(id ORDER BY path) files,array_agg(path ORDER BY path) paths FROM records
 WHERE @{exact_file} GROUP BY @{exact_key} HAVING count(*)>1
 UNION ALL
 SELECT 'related',concat_ws(' ',@{related_label}),array_agg(id ORDER BY path),array_agg(path ORDER BY path)
 FROM records WHERE @{related_file} GROUP BY @{related_key}
 HAVING @{versions}
 UNION ALL
 SELECT 'sample',concat_ws(' · ',a.series,b.series),ARRAY[a.id,b.id],ARRAY[a.path,b.path]
 FROM records a JOIN mymedia.sample_match p ON p.item_id=a.id AND a.sampled
 JOIN records b ON b.id=p.peer_id AND b.fingerprint=p.fingerprint
 WHERE @{sample_pair}
), page AS (
 SELECT kind,label,files,row_number() OVER (ORDER BY kind,label,paths[1],paths[2]) AS seq
 FROM candidates ORDER BY seq LIMIT @{duplicate_limit} OFFSET $2
), totals AS (
 SELECT count(*) FILTER(WHERE digest IS NULL) AS pending,
        count(*) FILTER(WHERE NOT sampled AND probe_duration>=@{sample_duration}) AS samples,
        count(*) FILTER(WHERE failed) AS failed,
        (SELECT count(*) FROM candidates) AS total
 FROM records
)
SELECT totals.*,p.seq,p.kind,p.label,c.disk_bytes AS allocated,c.path,c.bytes,c.id,c.revision::text,
       c.series,c.year,c.links,c.inode,c.digest,c.problem,c.manual_cut AS cut,
       c.has_tracks
FROM totals LEFT JOIN page p ON true LEFT JOIN records c ON c.id=ANY(p.files)
ORDER BY p.seq,array_position(p.files,c.id)
