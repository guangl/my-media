-- Share cut matching across the history shelves. Only the exact resume target
-- can anchor a work's history; its other versions still share watched state.
WITH viewing AS MATERIALIZED (
 SELECT c.id,c.library_id,c.series,c.year,c.season,c.episode,c.added_at,l.kind,
   NOT c.held AND c.problem='' AND c.missing_since IS NULL AND NOT c.root=ANY(l.unavailable) AS available,
   r.item_id,r.updated,r.dismissed,coalesce(r.watched,false) AS watched,coalesce(r.position,0) AS position
 FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.resume r ON r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)
 WHERE NOT c.removed
), additions AS MATERIALIZED (
 SELECT DISTINCT ON (library_id,series,year,single_id) id, added_at AS latest,
   first_value(id) OVER (work ORDER BY
     CASE WHEN season ~ '^[0-9]{1,6}$' THEN season::int END DESC NULLS LAST,
     CASE WHEN episode ~ '^[0-9]{1,6}$' THEN episode::int END DESC NULLS LAST,
     added_at DESC,id) AS newest_episode,
   count(*) OVER work AS copies
 FROM (SELECT id,library_id,series,year,season,episode,added_at,CASE WHEN series='' THEN id END single_id
       FROM viewing) entries
 WINDOW work AS (PARTITION BY library_id,series,year,single_id)
 ORDER BY library_id,series,year,single_id,added_at DESC,id
), featured AS (
 -- Rank works by arrival, but choose the playback target within each work.
 SELECT a.latest,a.id,coalesce(target.id,a.id) AS play_id
 FROM (SELECT id,latest FROM additions WHERE copies>1 ORDER BY latest DESC,id LIMIT 50) a
 JOIN mymedia.catalog_item w ON w.id=a.id
 JOIN mymedia.library l ON l.id=w.library_id
 LEFT JOIN LATERAL (
   WITH playable AS MATERIALIZED (
     SELECT c.id,c.path,coalesce(nullif(c.season,''),'1')::int AS season,c.episode::int AS episode,
       r.updated,r.watched,r.position,r.item_id
     FROM mymedia.catalog_item c
     LEFT JOIN mymedia.resume r ON r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)
     WHERE (c.library_id,c.series,c.year)=(w.library_id,w.series,w.year)
       AND NOT c.removed AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
       AND NOT c.root=ANY(l.unavailable)
       AND (c.season='' OR c.season ~ '^0*[1-9][0-9]{0,5}$')
       AND c.episode ~ '^0*[1-9][0-9]{0,5}$'
   ), last_played AS (
     SELECT * FROM playable WHERE watched OR position>0
     ORDER BY updated DESC,(id=item_id) DESC,season DESC,episode DESC,id LIMIT 1
   )
   SELECT p.id FROM playable p LEFT JOIN last_played prev ON true
   ORDER BY CASE
     WHEN prev.watched AND p.season=prev.season AND p.episode=prev.episode+1 THEN 0
     WHEN prev.watched AND p.season=prev.season+1 AND p.episode=1
       AND NOT EXISTS (SELECT 1 FROM playable later
                       WHERE later.season=prev.season AND later.episode>prev.episode) THEN 1
     WHEN p.id=prev.id THEN 2
     ELSE 3 END,p.season,p.episode,p.path,p.id LIMIT 1
 ) target ON l.kind IN ('series','anime','documentary')
), recent AS MATERIALIZED (
 SELECT newest_episode,latest,id FROM additions
 WHERE latest BETWEEN now() - interval '168 hours' AND now()
), recent_seasons AS (
 SELECT c.id,local.available,coalesce(plan.total,0) AS total
 FROM recent a JOIN mymedia.catalog_item c ON c.id=a.newest_episode
 JOIN mymedia.library l ON l.id=c.library_id
 CROSS JOIN LATERAL (
   SELECT count(DISTINCT CASE WHEN v.episode ~ '^[0-9]{1,6}$' THEN nullif(v.episode::int,0) END) AS available
   FROM mymedia.catalog_item v
   WHERE (v.library_id,v.series,v.year,v.season)=(c.library_id,c.series,c.year,c.season)
     AND NOT v.removed AND NOT v.held AND v.problem='' AND v.missing_since IS NULL
     AND NOT v.root=ANY(l.unavailable)
 ) local
 LEFT JOIN LATERAL (
   -- Only a contiguous guide from episode one establishes a season size.
   SELECT max(e.episode) AS total FROM mymedia.guide_episode e
   WHERE e.provider=c.provider AND e.external_id=c.external_id AND e.language=l.language
     AND e.mapping=@{mapping:c}
     AND e.season::text=c.season AND e.episode>0
   HAVING count(DISTINCT e.episode)=max(e.episode)
 ) plan ON true
 WHERE c.series<>'' AND c.season ~ '^[1-9][0-9]{0,5}$' AND c.episode ~ '^[1-9][0-9]{0,5}$'
), unseen AS (
 SELECT DISTINCT ON (work) candidate.id, candidate.latest
 FROM (
   SELECT c.id, mymedia.work_key(c.library_id,c.series,c.year,c.id) AS work,
     max(c.added_at) OVER (PARTITION BY c.library_id,c.series,c.year,CASE WHEN c.series='' THEN c.id END) AS latest,
     CASE WHEN c.season ~ '^[0-9]{1,6}$' THEN nullif(c.season::int,0) END AS season,
     CASE WHEN c.episode ~ '^[0-9]{1,6}$' THEN c.episode::int END AS episode
   FROM viewing c
   WHERE c.available AND c.kind IN ('movie','anime','series') AND NOT c.watched
 ) candidate
 ORDER BY work,season NULLS LAST,episode NULLS LAST,id
), tracked AS (
 SELECT DISTINCT library_id,series,year FROM viewing
 WHERE series<>'' AND ((id=item_id AND (watched OR position>0))
   OR id IN (SELECT item_id FROM mymedia.favorite WHERE kind='work'))
), unstarted AS MATERIALIZED (
 SELECT id,library_id,series,year,season,episode,added_at,kind FROM viewing
 WHERE available AND NOT watched AND position<=0 AND episode<>''
), new_episodes AS (
 SELECT DISTINCT ON (library_id,series,year,c.season,c.episode) c.id,c.added_at
 FROM tracked t JOIN unstarted c USING (library_id,series,year)
 WHERE c.kind IN ('anime','series')
 ORDER BY library_id,series,year,c.season,c.episode,c.added_at DESC,c.id
), previous AS (
 SELECT library_id,series,year,season,episode,updated FROM viewing
 WHERE watched AND id=item_id AND series<>'' AND episode ~ '^[0-9]{1,6}$'
 AND season ~ '^[0-9]{1,6}$' ORDER BY updated DESC LIMIT 100
), following AS (
 SELECT DISTINCT ON (p.library_id,p.series,p.year) p.updated,c.id
 FROM previous p JOIN unstarted c USING (library_id,series,year)
 WHERE CASE WHEN c.season ~ '^[0-9]{1,6}$' AND c.episode ~ '^[0-9]{1,6}$'
       THEN (c.season::int,c.episode::int)>(p.season::int,p.episode::int) ELSE false END
 ORDER BY p.library_id,p.series,p.year,p.updated DESC,c.season::int,c.episode::int,c.id
), shelves AS (
SELECT ARRAY(SELECT id FROM viewing
   WHERE id=item_id AND NOT watched AND position>0 AND (dismissed IS NULL OR dismissed<updated)
   ORDER BY updated DESC LIMIT 50) AS continuing,
 ARRAY(SELECT id FROM new_episodes ORDER BY added_at DESC,id LIMIT 50) AS following,
 ARRAY(SELECT id FROM unseen ORDER BY latest DESC,id LIMIT 50) AS unwatched,
 ARRAY(SELECT id FROM following ORDER BY updated DESC LIMIT 50) AS "nextUp",
 ARRAY(SELECT newest_episode FROM recent ORDER BY latest DESC,id) AS recent,
 ARRAY(SELECT play_id FROM featured ORDER BY latest DESC,id) AS updated,
 ARRAY(SELECT id FROM (
   SELECT DISTINCT ON (c.library_id,c.series,c.year,c.season,c.episode) c.id,c.changed_at
   FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
   WHERE NOT c.removed AND c.episode<>'' AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
   AND NOT c.root=ANY(l.unavailable) AND l.kind IN ('anime','series')
   -- Only check a matching guide when the episode has no explicit air date.
   AND (c.episode_air_date=(now() AT TIME ZONE 'Asia/Shanghai')::date
    OR (c.episode_air_date IS NULL AND NOT EXISTS (SELECT FROM mymedia.catalog_property p WHERE p.item_id=c.id AND p.path=ARRAY['episodeAirDate'] AND p.kind<>'null' AND p.string_value IS DISTINCT FROM '') AND EXISTS (
      SELECT 1 FROM mymedia.guide_episode e
      WHERE e.provider=c.provider AND e.external_id=c.external_id AND e.language=l.language
       AND e.mapping=@{mapping:c}
       AND e.season::text=c.season AND e.episode::text=c.episode
       AND e.air=(now() AT TIME ZONE 'Asia/Shanghai')::date)))
   ORDER BY c.library_id,c.series,c.year,c.season,c.episode,c.changed_at DESC,c.id
 ) today ORDER BY changed_at DESC,id LIMIT 50) AS today
)
SELECT shelves.*,s.id AS "itemId",s.available,s.total
FROM shelves LEFT JOIN recent_seasons s ON true ORDER BY s.id
