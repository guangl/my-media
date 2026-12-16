WITH members AS MATERIALIZED (
 SELECT w.*,EXISTS(SELECT FROM mymedia.favorite f WHERE f.kind='work' AND f.identity=w.identity) saved
 FROM mymedia.work_members w
), active AS (
 SELECT group_id, min(label) label, max(latest) latest,bool_or(work_saved) work_saved
 FROM members WHERE ($7='' OR group_id=nullif($7,'')::uuid)
 GROUP BY group_id
 HAVING bool_or(($1='' OR strpos(lower(concat_ws(' ',label,title,series,original,aliases)),lower($1))>0
   OR member IN (SELECT member FROM mymedia.work_files WHERE id=ANY($6::text[]::uuid[])))
   AND ($2='' OR kind=$2) AND (NOT $3 OR saved OR work_saved))
 AND ($4='' OR bool_or(member=(SELECT member FROM mymedia.work_files WHERE id=nullif($4,'')::uuid)))
), selected AS (
 SELECT * FROM active
 UNION ALL
 SELECT w.id,w.title,'-infinity'::timestamptz,w.saved FROM mymedia.work w
 WHERE ($7<>'' OR w.saved) AND ($7='' OR w.id=nullif($7,'')::uuid)
 AND $4='' AND $2='' AND (NOT $3 OR w.saved) AND strpos(lower(w.title),lower($1))>0
 AND NOT EXISTS (SELECT FROM members m WHERE m.group_id=w.id)
 ORDER BY latest DESC, group_id LIMIT 41 OFFSET $5
), page AS (
 SELECT * FROM selected ORDER BY latest DESC,group_id LIMIT 40
), cards AS (
 SELECT p.group_id,p.label,p.latest,p.work_saved,
 coalesce(jsonb_agg(jsonb_build_object('id',m.id,'title',m.title,'year',m.year,'kind',m.kind,
   'files',m.files,'edited',m.name IS NOT NULL,'saved',m.saved,
   'basis',CASE WHEN m.name IS NOT NULL THEN '人工确认' WHEN m.match_key LIKE 'tmdb-set/%'
     THEN 'TMDB 合集' WHEN m.member LIKE 'source/%' THEN '本地条目' ELSE '来源编号' END)
   ORDER BY m.latest DESC,m.id) FILTER (WHERE m.id IS NOT NULL),'[]') items
 FROM page p LEFT JOIN members m USING(group_id)
 GROUP BY p.group_id,p.label,p.latest,p.work_saved
)
SELECT jsonb_build_object('more',(SELECT count(*)>40 FROM selected),
 'groups',coalesce(jsonb_agg(jsonb_build_object('id',group_id,'title',label,'items',items,'saved',work_saved)
 ORDER BY latest DESC,group_id),'[]'),
 'suggestions',CASE WHEN ($4<>'' OR $7<>'') THEN (
   SELECT coalesce(jsonb_agg(row_to_json(candidate)),'[]') FROM (
     SELECT DISTINCT ON (m.member) m.id,m.title,m.kind,m.year
     FROM members m JOIN members anchor ON lower(m.suggestion)=lower(anchor.suggestion)
     JOIN page p ON p.group_id=anchor.group_id
     WHERE m.group_id<>p.group_id AND char_length(m.suggestion)>=2
       AND m.name IS NULL AND anchor.match_key NOT LIKE 'single/%'
     ORDER BY m.member,m.latest DESC LIMIT 12
   ) candidate
 ) ELSE '[]'::jsonb END)::text data FROM cards
