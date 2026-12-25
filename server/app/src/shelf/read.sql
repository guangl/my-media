WITH additions AS MATERIALIZED (
 SELECT DISTINCT ON (library_id,series,year,single_id) id, added_at AS latest,
   first_value(id) OVER (work ORDER BY
     CASE WHEN season ~ '^[0-9]{1,6}$' THEN season::int END DESC NULLS LAST,
     CASE WHEN episode ~ '^[0-9]{1,6}$' THEN episode::int END DESC NULLS LAST,
     added_at DESC,id) AS newest_episode,
   count(*) OVER work AS copies
 FROM (SELECT id,library_id,series,year,season,episode,added_at,CASE WHEN series='' THEN id END single_id
       FROM mymedia.catalog WHERE NOT removed) entries
 WINDOW work AS (PARTITION BY library_id,series,year,single_id)
 ORDER BY library_id,series,year,single_id,added_at DESC,id
), featured AS (
 -- Rank works by arrival, but choose the playback target within each work.
 SELECT a.latest,a.id,coalesce(target.id,a.id) AS play_id
 FROM (SELECT id,latest FROM additions WHERE copies>1 ORDER BY latest DESC,id LIMIT 50) a
 JOIN mymedia.catalog w ON w.id=a.id
 JOIN mymedia.library l ON l.id=w.library_id
 LEFT JOIN LATERAL (
   WITH playable AS MATERIALIZED (
     SELECT c.id,c.path,coalesce(nullif(c.season,''),'1')::int AS season,c.episode::int AS episode,
       r.updated,r.watched,r.position,r.item_id
     FROM mymedia.catalog c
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
 FROM recent a JOIN mymedia.catalog c ON c.id=a.newest_episode
 JOIN mymedia.library l ON l.id=c.library_id
 CROSS JOIN LATERAL (
   SELECT count(DISTINCT CASE WHEN v.episode ~ '^[0-9]{1,6}$' THEN nullif(v.episode::int,0) END) AS available
   FROM mymedia.catalog v
   WHERE (v.library_id,v.series,v.year,v.season)=(c.library_id,c.series,c.year,c.season)
     AND NOT v.removed AND NOT v.held AND v.problem='' AND v.missing_since IS NULL
     AND NOT v.root=ANY(l.unavailable)
 ) local
 LEFT JOIN LATERAL (
   -- Only a contiguous guide from episode one establishes a season size.
   SELECT max(e.episode) AS total FROM mymedia.guide g
   CROSS JOIN LATERAL jsonb_to_recordset(g.entries) e(season int,episode int)
   WHERE g.provider=c.provider AND g.external_id=c.external_id AND g.language=l.language
     AND g.mapping=CASE WHEN c.provider='bangumi' THEN c.season ELSE coalesce(c.fields->>'groupId','') END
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
   FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
   WHERE NOT c.removed AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
     AND NOT c.root=ANY(l.unavailable) AND l.kind IN ('movie','anime','series')
     AND NOT EXISTS (
       SELECT 1 FROM mymedia.resume r
       WHERE r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut) AND r.watched
     )
 ) candidate
 ORDER BY work,season NULLS LAST,episode NULLS LAST,id
), tracked AS (
 SELECT DISTINCT c.library_id,c.series,c.year FROM mymedia.catalog c
 JOIN (SELECT r.item_id FROM mymedia.resume r JOIN mymedia.catalog v ON v.id=r.item_id
       WHERE (r.watched OR r.position>0) AND r.watch_key=mymedia.cut_key(v.library_id,v.path,v.manual_cut)
       UNION SELECT item_id FROM mymedia.favorite WHERE kind='work') t ON t.item_id=c.id
 WHERE NOT c.removed AND c.series<>''
), new_episodes AS (
 SELECT DISTINCT ON (c.library_id,c.series,c.year,c.season,c.episode) c.id,c.added_at
 FROM tracked t JOIN mymedia.catalog c USING (library_id,series,year)
 JOIN mymedia.library l ON l.id=c.library_id
 WHERE NOT c.removed AND c.problem='' AND c.episode<>'' AND NOT c.held AND c.missing_since IS NULL
 AND NOT c.root=ANY(l.unavailable) AND l.kind IN ('anime','series')
 AND NOT EXISTS (SELECT 1 FROM mymedia.resume r WHERE r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)
                  AND (r.watched OR r.position>0))
 ORDER BY c.library_id,c.series,c.year,c.season,c.episode,c.added_at DESC,c.id
), previous AS (
 SELECT c.library_id,c.series,c.year,c.season,c.episode,r.updated
 FROM mymedia.resume r JOIN mymedia.catalog c ON r.item_id=c.id
 WHERE r.watched AND r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut) AND NOT c.removed AND c.series<>'' AND c.episode ~ '^[0-9]{1,6}$'
 AND c.season ~ '^[0-9]{1,6}$' ORDER BY r.updated DESC LIMIT 100
), following AS (
 SELECT DISTINCT ON (p.library_id,p.series,p.year) p.updated,n.id
 FROM previous p CROSS JOIN LATERAL (
  SELECT c.id FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
  WHERE c.library_id=p.library_id AND c.series=p.series AND c.year=p.year AND NOT c.removed
  AND NOT c.held AND c.problem='' AND c.missing_since IS NULL AND NOT c.root=ANY(l.unavailable)
  AND CASE WHEN c.season ~ '^[0-9]{1,6}$' AND c.episode ~ '^[0-9]{1,6}$'
      THEN (c.season::int,c.episode::int)>(p.season::int,p.episode::int) ELSE false END
  AND NOT EXISTS (SELECT 1 FROM mymedia.resume r WHERE r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)
                   AND (r.watched OR r.position>0))
  ORDER BY c.season::int,c.episode::int,c.id LIMIT 1
 ) n ORDER BY p.library_id,p.series,p.year,p.updated DESC
)
SELECT jsonb_build_object(
 'continuing',ARRAY(SELECT r.item_id FROM mymedia.resume r JOIN mymedia.catalog c ON c.id=r.item_id
   WHERE NOT c.removed AND NOT r.watched AND r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut) AND r.position>0 AND (r.dismissed IS NULL OR r.dismissed<r.updated)
   ORDER BY r.updated DESC LIMIT 50),
 'following',ARRAY(SELECT id FROM new_episodes ORDER BY added_at DESC,id LIMIT 50),
 'unwatched',ARRAY(SELECT id FROM unseen ORDER BY latest DESC,id LIMIT 50),
 'nextUp',ARRAY(SELECT id FROM following ORDER BY updated DESC LIMIT 50),
 'recent',ARRAY(SELECT newest_episode FROM recent ORDER BY latest DESC,id),
 'recentSeasons',ARRAY(SELECT jsonb_build_object('itemId',id,'available',available,'total',total)
   FROM recent_seasons ORDER BY id),
 'updated',ARRAY(SELECT play_id FROM featured ORDER BY latest DESC,id),
 'today',ARRAY(SELECT id FROM (
   SELECT DISTINCT ON (c.library_id,c.series,c.year,c.season,c.episode) c.id,c.changed_at
   FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
   WHERE NOT c.removed AND c.episode<>'' AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
   AND NOT c.root=ANY(l.unavailable) AND l.kind IN ('anime','series')
   -- Only unpack a matching guide when the episode has no explicit air date.
   AND (left(coalesce(c.fields->>'episodeAirDate',''),11)=to_char(now() AT TIME ZONE 'Asia/Shanghai','YYYY-MM-DD')
    OR (left(coalesce(c.fields->>'episodeAirDate',''),11)='' AND EXISTS (
      SELECT 1 FROM mymedia.guide g
      CROSS JOIN LATERAL jsonb_to_recordset(g.entries) e(season int,episode int,air date)
      WHERE g.provider=c.provider AND g.external_id=c.external_id AND g.language=l.language
       AND g.mapping=CASE WHEN c.provider='bangumi' THEN c.season ELSE coalesce(c.fields->>'groupId','') END
       AND e.season::text=c.season AND e.episode::text=c.episode
       AND e.air=(now() AT TIME ZONE 'Asia/Shanghai')::date)))
   ORDER BY c.library_id,c.series,c.year,c.season,c.episode,c.changed_at DESC,c.id
 ) today ORDER BY changed_at DESC,id LIMIT 50)
)
