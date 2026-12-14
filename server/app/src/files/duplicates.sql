WITH records AS MATERIALIZED (
 SELECT *,jsonb_build_object('path',path,'bytes',bytes,'id',id,'revision',revision,'links',links,
     'inode',inode,'digest',digest,'problem',problem,'info',media_info) AS details
 FROM mymedia.review_file WHERE library_id=$1::uuid
), candidates AS (
 SELECT 'exact' kind,digest label,jsonb_agg(details ORDER BY path) files FROM records
 WHERE digest IS NOT NULL GROUP BY digest HAVING count(*)>1
 UNION ALL
 SELECT 'related',concat_ws(' ',series,year,season,episode),jsonb_agg(details ORDER BY path)
 FROM records WHERE series<>'' GROUP BY series,year,season,episode
 HAVING count(*)>1 AND (count(DISTINCT digest)>1 OR count(digest)<count(*))
), page AS (
 SELECT * FROM candidates ORDER BY kind,label,files->0->>'path' LIMIT 30 OFFSET $2
)
SELECT jsonb_build_object('pending',(SELECT count(*) FROM records WHERE digest IS NULL),
 'total',(SELECT count(*) FROM candidates),
 'groups',coalesce((SELECT jsonb_agg(to_jsonb(page)) FROM page),'[]'))::text data
