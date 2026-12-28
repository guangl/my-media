WITH links AS (
 SELECT DISTINCT ON (subject,id) subject,id,relation FROM (
 SELECT subject,id,relation,0 AS priority FROM mymedia.related_anime
 UNION ALL SELECT id,subject,@{reverse},1 FROM mymedia.related_anime
 ) pairs ORDER BY subject,id,priority
), page AS MATERIALIZED (
 SELECT id,library_id,series,year,@{subject} subject,mymedia.cut_key(library_id,path,manual_cut) cut
 FROM mymedia.catalog_item WHERE library_id=$1::uuid AND id=ANY($2::text[]::uuid[]) AND NOT removed
), works AS (
 SELECT DISTINCT library_id,series,year FROM page WHERE series<>''
), films AS (
 SELECT p.id,count(DISTINCT link.id) AS total FROM page p
 JOIN links link ON link.subject=p.subject
 JOIN mymedia.catalog_item m ON @{subject:m}=link.id
 JOIN mymedia.library l ON l.id=m.library_id
 WHERE NOT m.removed AND NOT m.held AND m.problem='' AND m.missing_since IS NULL
 AND NOT l.retired AND NOT m.root=ANY(l.unavailable) AND @{movie_link}
 GROUP BY p.id
), episodes AS (
 SELECT c.library_id,c.series,c.year,c.season,c.episode,bool_or(coalesce(r.watched,false)) watched,
   bool_or(r.position>0) started,
   bool_or(c.added_at >= now()-interval '7 days') fresh
 FROM works w JOIN mymedia.catalog_item c USING(library_id,series,year)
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
)
SELECT p.id,coalesce(s.seasons,0) AS seasons,coalesce(s.episodes,0) AS episodes,
 coalesce(s.specials,0) AS specials,coalesce(s.watched,0) AS watched,
 p.series,p.year,coalesce(s.fresh,false) AS fresh,
 (SELECT count(*) FROM mymedia.catalog_item v
   WHERE v.library_id=p.library_id AND NOT v.removed AND mymedia.cut_key(v.library_id,v.path,v.manual_cut)=p.cut) AS versions,
 f.total AS films,nullif(s.in_progress,false) AS "inProgress"
FROM page p LEFT JOIN films f ON f.id=p.id LEFT JOIN stats s USING(library_id,series,year)
