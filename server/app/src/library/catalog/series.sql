, gaps(series,year,episodes) AS (
    VALUES ($11::text, $12::text, $13::text)
), grouped AS (
    SELECT @{id} AS identity,
           min(coalesce(nullif(series,''),path)) AS name, min(year) AS release_year,
           min(id::text) AS representative,
           mode() WITHIN GROUP (ORDER BY coalesce(nullif(meta_title,''),nullif(series,''))) AS title,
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
    HAVING $10::bool IS NULL OR bool_or(g.episodes IS NOT NULL)=$10
), ordered AS MATERIALIZED (
    SELECT *,row_number() OVER (ORDER BY rank,name,release_year,identity) AS pos FROM grouped
), page AS (
    SELECT * FROM ordered
    WHERE $2='' OR pos>(SELECT pos FROM ordered WHERE identity=$2)
    ORDER BY pos LIMIT 51
)
SELECT totals.total,totals.pending AS pending_total,p.representative AS id,p.identity,p.name,
       coalesce(p.title,p.name) AS title,coalesce(p.image,'') AS thumbnail,
       p.release_year AS year,p.episodes::text,p.files::text,coalesce(p.seasons,'') AS seasons,
       coalesce(p.missing,'') AS missing,p.issues::text,p.pending::text
FROM (SELECT count(*)::int AS total,coalesce(sum(pending),0)::int AS pending FROM ordered) totals
LEFT JOIN page p ON true ORDER BY p.pos
