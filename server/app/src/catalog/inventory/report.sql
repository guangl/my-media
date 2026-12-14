WITH season_counts AS (
 SELECT series,year,season,count(*) FILTER(WHERE state='present') AS present,
   count(*) FILTER(WHERE state='missing') AS missing,
   count(*) FILTER(WHERE state='unknown') AS unknown,
   min(air) FILTER(WHERE state='upcoming') AS upcoming,
   bool_or(season_ignore) AS ignored,bool_or(work_ignore) AS muted,
   coalesce(jsonb_agg(jsonb_build_object('episode',episode,'title',title,'summary',summary,
    'date',air,'state',state,'action',action) ORDER BY episode)
    FILTER(WHERE state='missing' OR action IS NOT NULL),'[]') AS details
 FROM mymedia.episode_inventory WHERE library_id=$1::uuid GROUP BY series,year,season
), works AS (
 SELECT series,year, sum(present) AS present, sum(missing) AS missing,
   min(upcoming) AS upcoming,bool_or(muted) AS muted,
   jsonb_agg(to_jsonb(s)-'series'-'year'-'muted' ORDER BY season) AS seasons
 FROM season_counts s GROUP BY series,year
)
SELECT coalesce(jsonb_agg(to_jsonb(w) ORDER BY missing DESC,series,year),'[]')::text AS data FROM works w
