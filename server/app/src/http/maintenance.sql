WITH originals AS MATERIALIZED (
 SELECT c.id,c.series,c.season,c.episode,c.revision,i.bangumi_episode,e.targets,'日文原文'::text issues
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.anime_episode e USING(bangumi_episode)
 WHERE NOT c.removed AND NOT l.retired AND l.kind='anime' AND l.language LIKE 'zh%'
 AND c.fields->>'_episodeFallback'='ja'
), actionable AS (
 SELECT id,series,season,episode,revision,bangumi_episode,targets,
   array_to_string(array_remove(array_remove(string_to_array(issues,'、'),'日期不符'),'缺播出日期'),'、') issues
 FROM mymedia.metadata_quality
), quality AS MATERIALIZED (
 SELECT * FROM actionable WHERE issues<>'' AND $2<>'日文原文' AND strpos(issues,$2)>0
 UNION ALL SELECT * FROM originals WHERE $2='日文原文'
)
SELECT json_build_object(
 'settings',(SELECT row_to_json(m) FROM mymedia.maintenance m),
 'release',(SELECT row_to_json(r) FROM mymedia.anime_mapping_release r),
 'logs',(SELECT json_agg(t) FROM (SELECT * FROM mymedia.sync_log ORDER BY id DESC LIMIT 12)t),
 'originals',(SELECT count(*) FROM originals),
 'count',(SELECT count(*) FROM quality),
 'quality',(SELECT json_agg(t) FROM (SELECT * FROM quality ORDER BY (issues LIKE '%映射冲突%') DESC,series,season,episode,id LIMIT 30 OFFSET $1::int)t),
 'libraries',(SELECT json_agg(json_build_object('id',l.id,'name',name,'roots',roots,'rule',r)) FROM mymedia.library l LEFT JOIN mymedia.organize_rule r ON r.library_id=l.id
 WHERE NOT retired AND kind IN ('anime','series','movie','documentary') AND NOT EXISTS(SELECT FROM unnest(roots) root WHERE root LIKE '%/.private-video')),
 'attempts',(SELECT json_agg(t) FROM (SELECT series,season,episode,result,updated FROM mymedia.organize_attempt JOIN mymedia.catalog ON item_id=id ORDER BY updated DESC LIMIT 10)t),
 'notices',(SELECT json_agg(t) FROM (SELECT * FROM mymedia.notice ORDER BY id DESC LIMIT 50)t)
)::text AS data
