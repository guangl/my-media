WITH aired AS MATERIALIZED (
 SELECT g.provider,g.external_id,g.language,g.mapping,e.season::text,e.episode::text
 FROM mymedia.guide g CROSS JOIN LATERAL jsonb_to_recordset(g.entries) e(season int,episode int,air date)
 WHERE $1 AND e.air=(now() AT TIME ZONE 'Asia/Shanghai')::date
), additions AS MATERIALIZED (
 SELECT DISTINCT ON (library_id,series,year,single_id) id, added_at AS latest,
   first_value(id) OVER (work ORDER BY
     CASE WHEN season ~ '^[0-9]{1,6}$' THEN season::int END DESC NULLS LAST,
     CASE WHEN episode ~ '^[0-9]{1,6}$' THEN episode::int END DESC NULLS LAST,
     added_at DESC,id) AS newest_episode,
   count(*) OVER work AS copies
 FROM (SELECT id,library_id,series,year,season,episode,added_at,CASE WHEN series='' THEN id END single_id
       FROM mymedia.catalog WHERE $1 AND NOT removed) entries
 WINDOW work AS (PARTITION BY library_id,series,year,single_id)
 ORDER BY library_id,series,year,single_id,added_at DESC,id
), tracked AS (
 SELECT DISTINCT c.library_id,c.series,c.year FROM mymedia.catalog c
 JOIN (SELECT r.item_id FROM mymedia.resume r JOIN mymedia.catalog v ON v.id=r.item_id
       WHERE (r.watched OR r.position>0) AND r.watch_key=mymedia.cut_key(v.library_id,v.path,v.manual_cut)
       UNION SELECT item_id FROM mymedia.favorite WHERE kind='work') t ON t.item_id=c.id
 WHERE $1 AND NOT c.removed AND c.series<>''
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
 WHERE $1 AND r.watched AND r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut) AND NOT c.removed AND c.series<>'' AND c.episode ~ '^[0-9]{1,6}$'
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
 'playlists',coalesce((SELECT jsonb_agg(jsonb_build_object('id',id,'title',title,'summary',summary,
   'coverId',coalesce(cover_id::text,''),'items',items,'currentId',coalesce(current_id::text,''),
   'revision',revision,'pinned',pinned) ORDER BY pinned DESC,updated DESC,id) FROM mymedia.playlist WHERE NOT deleted),'[]'),
 'favorites',coalesce((SELECT jsonb_agg(jsonb_build_object('kind',kind,'name',name,'itemId',coalesce(item_id::text,''),
    'bangumiCharacterId',CASE WHEN kind='character' AND identity LIKE 'BGM:%' THEN substr(identity,5) ELSE '' END,
    'tmdbPersonId',CASE WHEN kind='person' AND identity LIKE 'TMDB:%' THEN substr(identity,6) ELSE '' END) ORDER BY added DESC,identity) FROM mymedia.favorite),'[]'),
 'continuing',ARRAY(SELECT r.item_id FROM mymedia.resume r JOIN mymedia.catalog c ON c.id=r.item_id
   WHERE $1 AND NOT c.removed AND NOT r.watched AND r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut) AND r.position>0 AND (r.dismissed IS NULL OR r.dismissed<r.updated)
   ORDER BY r.updated DESC LIMIT 50),
 'following',ARRAY(SELECT id FROM new_episodes ORDER BY added_at DESC,id LIMIT 50),
 'nextUp',ARRAY(SELECT id FROM following ORDER BY updated DESC LIMIT 50),
 'recent',ARRAY(SELECT newest_episode FROM additions
   WHERE latest BETWEEN now() - interval '168 hours' AND now()
   ORDER BY latest DESC,id),
 'updated',ARRAY(SELECT id FROM additions WHERE copies>1 ORDER BY latest DESC,id LIMIT 50),
 'today',ARRAY(SELECT id FROM (
   SELECT DISTINCT ON (c.library_id,c.series,c.year,c.season,c.episode) c.id,c.changed_at
   FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
   LEFT JOIN aired g ON g.provider=c.provider AND g.external_id=c.external_id AND g.season=c.season AND g.episode=c.episode
    AND g.language=l.language AND g.mapping=CASE WHEN c.provider='bangumi' THEN c.season ELSE coalesce(c.fields->>'groupId','') END
   WHERE $1 AND NOT c.removed AND c.episode<>'' AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
   AND NOT c.root=ANY(l.unavailable) AND l.kind IN ('anime','series')
   AND (c.fields->>'episodeAirDate'=to_char(now() AT TIME ZONE 'Asia/Shanghai','YYYY-MM-DD')
    OR (coalesce(c.fields->>'episodeAirDate','')='' AND g.provider IS NOT NULL))
   ORDER BY c.library_id,c.series,c.year,c.season,c.episode,c.changed_at DESC,c.id
 ) today ORDER BY changed_at DESC,id LIMIT 50)
)::text AS data
