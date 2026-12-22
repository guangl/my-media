WITH selected AS (
 SELECT c.* FROM mymedia.catalog c JOIN jsonb_to_recordset($2::jsonb) q(id uuid,revision bigint)
 USING(id,revision) WHERE NOT removed AND library_id=$1::uuid
 AND ($3<>'intake' OR (note='等待入库整理' AND NOT EXISTS(SELECT FROM mymedia.organize_rule WHERE library_id=c.library_id)))
), targets AS (
 SELECT DISTINCT ON(c.id) c.*,l.roots,l.naming,l.unavailable FROM selected s JOIN mymedia.catalog c
 ON c.library_id=s.library_id AND NOT c.removed AND
 (c.id=s.id OR ($3='work' AND c.series<>'' AND c.series=s.series AND c.year=s.year)
    OR ($3='episode' AND mymedia.watch_key(s.library_id,s.path)=mymedia.watch_key(c.library_id,c.path)))
 JOIN mymedia.library l ON l.id=c.library_id AND NOT l.retired
 WHERE (SELECT count(*) FROM selected)=jsonb_array_length($2::jsonb)
 ORDER BY c.id LIMIT 1001
)
SELECT json_build_object('id',id,'root',root,'roots',roots,'path',path,'fingerprint',fingerprint,
 'preserve_stem',provider='av' OR root LIKE '%/.private-video',
 'title',CASE WHEN naming LIKE '{flat}%' AND episode<>'' AND series<>'' THEN series ELSE coalesce(nullif(fields->>'title',''),series) END,'year',year,'season',season,'episode',episode,
 'tracks',media_info->'tracks','naming',naming,'quality',coalesce(media_info->>'resolution',''),
 'valid',root=ANY(roots) AND NOT root=ANY(unavailable) AND NOT held AND missing_since IS NULL)::text AS data FROM targets ORDER BY path
