WITH files AS MATERIALIZED (
 SELECT library_id,series,year,season,episode,added_at,problem,missing_since,held,
     media_info->>'video' codec,media_info->>'hdr' hdr,external_id,
     media_info->>'captionReview'='missing' AND coalesce(media_info->>'chinese','')<>'yes' AND coalesce(media_info->>'sidecar','no')='no' no_chinese, media_info->>'resolution' resolution,
     (media_info->>'duration')::float8 duration,
     CASE WHEN split_part(fingerprint,':',3) ~ '^[0-9]{1,20}$' THEN split_part(fingerprint,':',3)::numeric END bytes
 FROM mymedia.catalog WHERE NOT removed
), counts AS (
 SELECT library_id,count(*) files,count(DISTINCT (series,year)) works,
   count(DISTINCT (series,year,season)) FILTER(WHERE season<>'') seasons,
   count(DISTINCT (series,year,season,episode)) FILTER(WHERE episode<>'') episodes,
   coalesce(sum(bytes),0) bytes,coalesce(sum(duration),0) seconds,
   count(*) FILTER(WHERE missing_since IS NOT NULL OR held) unavailable,
   count(*) FILTER(WHERE hdr='yes') hdr,count(*) FILTER(WHERE no_chinese) no_chinese,
   count(*) FILTER(WHERE external_id='') unmatched,
   count(*) FILTER(WHERE problem<>'') problems,
   count(*) FILTER(WHERE added_at>now()-interval '24 hours') recent
 FROM files GROUP BY library_id
), codecs AS (
 SELECT library_id,jsonb_object_agg(codec,n) codecs FROM
  (SELECT library_id,codec,count(*) n FROM files WHERE codec IS NOT NULL GROUP BY library_id,codec) a GROUP BY library_id
), resolutions AS (
 SELECT library_id,jsonb_object_agg(resolution,n) pixels FROM
  (SELECT library_id,resolution,count(*) n FROM files WHERE resolution IS NOT NULL GROUP BY library_id,resolution) a GROUP BY library_id
), missing AS (
 SELECT library_id,count(*) gaps FROM mymedia.episode_inventory WHERE state='missing' GROUP BY library_id
), libraries AS (
 SELECT l.id,l.name,l.kind,c.hdr,c.unmatched,c.no_chinese,resolutions.pixels,coalesce(missing.gaps,0) gaps,coalesce(c.files,0) files,c.works,c.seasons,c.episodes,c.bytes,c.seconds,
    c.unavailable,c.problems,c.recent,codecs.codecs,cardinality(l.unavailable) offline
 FROM mymedia.library l LEFT JOIN counts c ON c.library_id=l.id LEFT JOIN codecs ON codecs.library_id=l.id LEFT JOIN resolutions ON resolutions.library_id=l.id LEFT JOIN missing ON missing.library_id=l.id WHERE NOT retired
)
SELECT jsonb_build_object('libraries',coalesce((SELECT jsonb_agg(to_jsonb(l) ORDER BY l.name) FROM libraries l),'[]'),
 'upgrades',coalesce((SELECT jsonb_agg(to_jsonb(u) ORDER BY u.id DESC) FROM mymedia.upgrade_log u),'[]'),
 'databaseBytes',pg_database_size(current_database()),
 'waiting',(SELECT count(*) FROM mymedia.scan WHERE status='queued'),
 'latest',coalesce((SELECT jsonb_agg(to_jsonb(r)) FROM (SELECT coalesce(nullif(fields->>'title',''),series) title,added_at FROM mymedia.catalog WHERE NOT removed ORDER BY added_at DESC,id LIMIT 6) r),'[]'),
 'failedScans',(SELECT count(*) FROM mymedia.scan WHERE status='failed' AND updated>now()-interval '24 hours'))::text AS data
