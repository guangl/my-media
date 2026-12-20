, gaps AS (
    SELECT * FROM jsonb_to_recordset($11::jsonb->'works') AS g(series text,year text,episodes text)
), grouped AS (
    SELECT coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
           mymedia.work_key(library_id,series,year,id)) AS identity,
           min(coalesce(nullif(series,''),path)) AS name, min(year) AS release_year,
           min(id::text) AS representative,
           mode() WITHIN GROUP (ORDER BY coalesce(nullif(fields->>'title',''),nullif(series,''))) AS title,
           min(nullif(thumbnail,'')) AS image,
           min(relevance) AS rank,
           count(DISTINCT (season,episode)) FILTER (WHERE episode<>'') AS episodes,
           count(*) AS files,
           string_agg(DISTINCT season,',') FILTER (WHERE season ~ '^[0-9]{1,5}$') AS seasons,
           count(*) FILTER (WHERE state IN ('queued','running')) AS pending,
           count(*) FILTER (WHERE state IN ('error','held','missing','offline')) AS issues,
           max(g.episodes) AS missing
    FROM filtered LEFT JOIN gaps g USING(series,year) WHERE $6::text=''
    GROUP BY 1
    HAVING $11::jsonb IS NULL OR bool_or(g.episodes IS NOT NULL)=($11::jsonb->>'include')::boolean
), ordered AS MATERIALIZED (
    SELECT *,row_number() OVER (ORDER BY rank,name,release_year,identity) AS pos FROM grouped
), page AS (
    SELECT * FROM ordered
    WHERE $2='' OR pos>(SELECT pos FROM ordered WHERE identity=$2)
    ORDER BY pos LIMIT 51
)
SELECT jsonb_build_object(
    'total',(SELECT count(*) FROM ordered),
    'pending',(SELECT coalesce(sum(pending),0) FROM ordered),
    'next',CASE WHEN count(*)>50 THEN (array_agg(identity ORDER BY pos))[50] ELSE '' END,
    'items',coalesce(jsonb_agg(jsonb_build_object(
       'id',representative,'workKey',identity,'series',name,'title',coalesce(title,name),
       'thumbnail',coalesce(image,''),'fields',jsonb_build_array(
         jsonb_build_object('key','year','value',release_year),
         jsonb_build_object('key','episodes','value',episodes::text),
         jsonb_build_object('key','files','value',files::text),
         jsonb_build_object('key','seasons','value',coalesce(seasons,'')),
         jsonb_build_object('key','missing','value',coalesce(missing,'')),
         jsonb_build_object('key','issues','value',issues::text),
         jsonb_build_object('key','pending','value',pending::text)
       )) ORDER BY pos) FILTER(WHERE n<=50),'[]'::jsonb)
)::text AS data FROM (SELECT *,row_number() OVER(ORDER BY pos) AS n FROM page) rows
