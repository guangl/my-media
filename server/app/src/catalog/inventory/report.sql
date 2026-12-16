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
), absent AS (
 SELECT DISTINCT c.series,c.year,r.id,r.title,r.relation
 FROM mymedia.catalog c JOIN mymedia.related_anime r ON mymedia.subject_id(c.provider,c.external_id,c.fields)=r.subject
 WHERE c.library_id=$1::uuid AND NOT c.removed AND c.series<>''
 AND NOT EXISTS (SELECT FROM mymedia.catalog m JOIN mymedia.library l ON l.id=m.library_id
   WHERE mymedia.subject_id(m.provider,m.external_id,m.fields)=r.id AND NOT m.removed AND NOT m.held
   AND m.missing_since IS NULL AND NOT l.retired)
), related AS (
 SELECT series,year,jsonb_agg(to_jsonb(a)-'series'-'year' ORDER BY relation,title,id) AS items
 FROM absent a GROUP BY series,year
), works AS (
 SELECT series,year, sum(present) AS present, sum(missing) AS missing,
   min(upcoming) AS upcoming,bool_or(muted) AS muted,
   jsonb_agg(to_jsonb(s)-'series'-'year'-'muted' ORDER BY season) AS seasons
 FROM season_counts s GROUP BY series,year
)
SELECT coalesce(jsonb_agg(jsonb_build_object('series',series,'year',year,
 'present',coalesce(w.present,0),'missing',coalesce(w.missing,0),'muted',coalesce(w.muted,false) OR o.action IS NOT NULL,
 'upcoming',w.upcoming,'seasons',coalesce(w.seasons,'[]'),'related',coalesce(r.items,'[]'))
 ORDER BY coalesce(w.missing,0) DESC,series,year),'[]')::text AS data
 FROM works w FULL JOIN related r USING(series,year)
 LEFT JOIN (SELECT series,year,action FROM mymedia.episode_override WHERE library_id=$1::uuid AND season=-1 AND episode=0) o USING(series,year)
