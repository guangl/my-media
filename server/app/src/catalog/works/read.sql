WITH members AS MATERIALIZED (
 SELECT w.id,w.identity,w.kind,w.year,w.title,w.series,w.original,w.aliases,w.name,w.label,
   w.group_id,w.files,w.latest,EXISTS(SELECT FROM mymedia.favorite f WHERE f.kind='work' AND f.identity=w.identity) saved
 FROM mymedia.work_members w
), selected AS (
 SELECT group_id, min(label) label, max(latest) latest
 FROM members GROUP BY group_id
 HAVING bool_or(($1='' OR strpos(lower(concat_ws(' ',label,title,series,original,aliases)),lower($1))>0
   OR identity IN (SELECT mymedia.work_key(library_id,series,year,id) FROM mymedia.catalog
     WHERE id=ANY($6::text[]::uuid[]) AND NOT removed))
   AND ($2='' OR kind=$2) AND (NOT $3 OR saved))
 AND ($4='' OR bool_or(identity=(SELECT mymedia.work_key(library_id,series,year,id)
    FROM mymedia.catalog WHERE id=nullif($4,'')::uuid AND NOT removed)))
 ORDER BY latest DESC, group_id LIMIT 41 OFFSET $5
), page AS (
 SELECT * FROM selected ORDER BY latest DESC,group_id LIMIT 40
), cards AS (
 SELECT p.group_id,p.label,p.latest,
 jsonb_agg(jsonb_build_object('id',m.id,'title',m.title,'year',m.year,'kind',m.kind,
   'files',m.files,'edited',m.name IS NOT NULL,'saved',m.saved)
   ORDER BY m.latest DESC,m.id) items
 FROM page p JOIN members m USING(group_id)
 GROUP BY p.group_id,p.label,p.latest
)
SELECT jsonb_build_object('more',(SELECT count(*)>40 FROM selected),
 'groups',coalesce(jsonb_agg(jsonb_build_object('id',group_id,'title',label,'items',items)
 ORDER BY latest DESC,group_id),'[]'))::text data FROM cards
