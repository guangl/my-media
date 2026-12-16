WITH ignored AS (
 SELECT series,year FROM mymedia.duplicate_ignore WHERE library_id=$1::uuid
), records AS MATERIALIZED (
 SELECT r.*,s.item_id IS NOT NULL sampled,s.signature='[]'::jsonb failed,s.peers,
   c.manual_cut, i.series IS NOT NULL muted,
   jsonb_build_object('allocated',d.allocated::text,'path',r.path,'bytes',r.bytes,'id',r.id,'revision',r.revision::text,
     'series',r.series,'year',r.year,'links',r.links,'inode',r.inode,'digest',r.digest,
     'problem',r.problem,'info',r.media_info,'cut',c.manual_cut) AS details
 FROM mymedia.review_file r JOIN mymedia.catalog c ON c.id=r.id
 LEFT JOIN mymedia.file_digest d ON d.item_id=r.id AND d.fingerprint=r.fingerprint
 LEFT JOIN mymedia.media_sample s ON s.item_id=r.id AND s.fingerprint=r.fingerprint
 LEFT JOIN ignored i ON i.series=r.series AND i.year=r.year
 WHERE r.library_id=$1::uuid
), candidates AS (
 SELECT 'exact' kind,digest label,jsonb_agg(details ORDER BY path) files FROM records
 WHERE digest IS NOT NULL AND NOT muted GROUP BY digest HAVING count(*)>1
 UNION ALL
 SELECT 'related',concat_ws(' ',series,year,season,episode),jsonb_agg(details ORDER BY path)
 FROM records WHERE series<>'' AND NOT muted GROUP BY series,year,season,episode,manual_cut
 HAVING count(*)>1 AND (count(DISTINCT digest)>1 OR count(digest)<count(*))
 UNION ALL
 SELECT 'sample',concat_ws(' · ',a.series,b.series),jsonb_build_array(a.details,b.details)
 FROM records a CROSS JOIN LATERAL jsonb_to_recordset(a.peers) p(id uuid,stamp text)
 JOIN records b ON b.id=p.id AND b.fingerprint=p.stamp
 WHERE NOT a.muted AND NOT b.muted AND a.manual_cut IS NOT DISTINCT FROM b.manual_cut
 AND (a.digest IS NULL OR a.digest IS DISTINCT FROM b.digest)
), page AS (
 SELECT * FROM candidates ORDER BY kind,label,files->0->>'path',files->1->>'path' LIMIT 30 OFFSET $2
)
SELECT jsonb_build_object('pending',(SELECT count(*) FROM records WHERE digest IS NULL),
 'samples',(SELECT count(*) FROM records WHERE NOT sampled AND (media_info->>'duration')::float8>=30),
 'failed',(SELECT count(*) FROM records WHERE failed),
 'ignored',coalesce((SELECT jsonb_agg(to_jsonb(i) ORDER BY series,year) FROM ignored i),'[]'),
 'total',(SELECT count(*) FROM candidates),
 'groups',coalesce((SELECT jsonb_agg(to_jsonb(page)) FROM page),'[]'))::text data
