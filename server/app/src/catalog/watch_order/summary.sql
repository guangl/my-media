WITH page AS MATERIALIZED (
 SELECT id,library_id,series,year,mymedia.subject_id(provider,external_id,fields) subject,mymedia.cut_key(library_id,path,manual_cut) cut
 FROM mymedia.catalog WHERE library_id=$1::uuid AND id=ANY($2::text[]::uuid[]) AND NOT removed
), works AS (
 SELECT DISTINCT library_id,series,year FROM page WHERE series<>''
), films AS (
 SELECT p.id,count(DISTINCT link.id) AS total FROM page p
 JOIN mymedia.anime_links link ON link.subject=p.subject
 JOIN mymedia.catalog m ON mymedia.subject_id(m.provider,m.external_id,m.fields)=link.id
 JOIN mymedia.library l ON l.id=m.library_id
 WHERE NOT m.removed AND NOT m.held AND m.problem='' AND m.missing_since IS NULL
 AND NOT l.retired AND NOT m.root=ANY(l.unavailable) AND (l.kind='movie' OR link.relation='剧场版')
 GROUP BY p.id
), episodes AS (
 SELECT c.library_id,c.series,c.year,c.season,c.episode,bool_or(coalesce(r.watched,false)) watched,
   bool_or(r.position>0) started,
   bool_or(c.added_at >= now()-interval '7 days') fresh
 FROM works w JOIN mymedia.catalog c USING(library_id,series,year)
 JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.resume r ON r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)
 WHERE NOT c.removed AND c.episode<>'' AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
 AND NOT c.root=ANY(l.unavailable)
 GROUP BY c.library_id,c.series,c.year,c.season,c.episode
), stats AS (
 SELECT library_id,series,year,count(DISTINCT season) FILTER (WHERE season NOT IN ('0','00','')) seasons,
 count(*) FILTER (WHERE season NOT IN ('0','00')) episodes,
 count(*) FILTER (WHERE season IN ('0','00')) specials,
 bool_or(started AND NOT watched) in_progress,
 count(*) FILTER (WHERE watched) watched, bool_or(fresh AND NOT watched) fresh
 FROM episodes GROUP BY library_id,series,year
), guide AS (
 SELECT g.library_id,g.series,g.year,count(*) FILTER (WHERE g.season > 0 AND state='missing') missing,
 min(air) FILTER (WHERE g.season > 0 AND state='upcoming') upcoming
 FROM mymedia.episode_inventory g JOIN works USING(library_id,series,year)
 WHERE g.library_id=$1::uuid GROUP BY g.library_id,g.series,g.year
)
SELECT coalesce(jsonb_object_agg(p.id,jsonb_build_object(
 'seasons',coalesce(s.seasons,0),'episodes',coalesce(s.episodes,0),'specials',coalesce(s.specials,0),
 'watched',coalesce(s.watched,0),'missing',coalesce(g.missing,0),'upcoming',g.upcoming,
 'fresh',coalesce(s.fresh,false),'versions',(SELECT count(*) FROM mymedia.catalog v
   WHERE v.library_id=p.library_id AND NOT v.removed AND mymedia.cut_key(v.library_id,v.path,v.manual_cut)=p.cut)
) || jsonb_strip_nulls(jsonb_build_object('films',f.total,'inProgress',nullif(s.in_progress,false)))), '{}')::text data
FROM page p LEFT JOIN films f ON f.id=p.id LEFT JOIN stats s USING(library_id,series,year) LEFT JOIN guide g USING(library_id,series,year)
