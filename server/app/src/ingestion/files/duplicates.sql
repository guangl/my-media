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
), grouped AS (
 SELECT 'exact' kind,@{exact_key} label,dense_rank() OVER(ORDER BY @{exact_key}) group_id,
        id,path,digest,row_number() OVER(PARTITION BY @{exact_key} ORDER BY path,id) member_no
 FROM records WHERE @{exact_file}
 UNION ALL
 SELECT 'related',concat_ws(' ',@{related_label}),dense_rank() OVER(ORDER BY @{related_key}),
        id,path,digest,row_number() OVER(PARTITION BY @{related_key} ORDER BY path,id)
 FROM records WHERE @{related_file}
), pairs AS (
 SELECT row_number() OVER(ORDER BY a.id,b.id) group_id,concat_ws(' · ',a.series,b.series) label,
        a.id first_id,b.id second_id,a.path first_path,b.path second_path
 FROM records a JOIN mymedia.sample_match p ON p.item_id=a.id AND a.sampled
 JOIN records b ON b.id=p.peer_id AND b.fingerprint=p.fingerprint
 WHERE @{sample_pair}
), candidates AS (
 SELECT kind,label,group_id,min(path) FILTER (WHERE member_no=1) first_path,min(path) FILTER (WHERE member_no=2) second_path
 FROM grouped GROUP BY kind,label,group_id
 HAVING (kind='exact' AND count(*)>1) OR (kind='related' AND (@{versions}))
 UNION ALL
 SELECT 'sample',label,group_id,first_path,second_path FROM pairs
), members AS (
 SELECT kind,group_id,id,member_no FROM grouped
 UNION ALL SELECT 'sample',group_id,first_id,1 FROM pairs
 UNION ALL SELECT 'sample',group_id,second_id,2 FROM pairs
), page AS (
 SELECT kind,label,group_id,row_number() OVER (ORDER BY kind,label,first_path,second_path,group_id) AS seq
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
FROM totals LEFT JOIN page p ON true LEFT JOIN members m USING(kind,group_id) LEFT JOIN records c ON c.id=m.id
ORDER BY p.seq,m.member_no
