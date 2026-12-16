-- Overrides belong to the existing logical film or show, never to an episode.
-- A blank name pins a work separately even after a rescan.
CREATE TABLE mymedia.work_group_override (
 identity text PRIMARY KEY,
 library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
 name text NOT NULL CHECK (char_length(name) <= 160)
);

CREATE VIEW mymedia.work_members AS
WITH ranked AS (
 SELECT c.id, c.library_id, c.added_at,
   mymedia.work_key(c.library_id,c.series,c.year,c.id) identity
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('movie','series','anime','documentary')
), representatives AS (
 SELECT DISTINCT ON (identity) id,identity,added_at latest,count(*) OVER (PARTITION BY identity) files
 FROM ranked ORDER BY identity,added_at DESC,id
), members AS (
 SELECT r.*,c.library_id,l.kind,c.year,c.series,c.fields->>'original' original,c.fields->>'aliases' aliases,
   coalesce(nullif(btrim(c.fields->>'title'),''),nullif(c.series,''),c.path) title,
   CASE WHEN l.kind='movie' AND c.provider='tmdb' AND c.external_id=c.fields->>'_setMovie'
     THEN s.title END collection
 FROM representatives r JOIN mymedia.catalog c USING(id) JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.collection_source s ON s.external_id=c.fields->>'_setId' AND s.language=l.language
), names AS (
 SELECT m.*,o.name,
   btrim(regexp_replace(coalesce(nullif(collection,''),title),
     '[:：].*$|[（(](系列|Collection)[）)]$| Collection$','','i')) base
 FROM members m LEFT JOIN mymedia.work_group_override o USING(identity)
), candidates AS (
 SELECT *, btrim(regexp_replace(base,'[2-9]$','')) stem FROM names
), resolved AS (
 SELECT a.*,CASE
   WHEN a.name='' THEN a.title
   WHEN a.name IS NOT NULL THEN a.name
   WHEN b.base IS NOT NULL THEN b.base
   WHEN char_length(a.base)>=2 THEN a.base
   ELSE a.title END label
 FROM candidates a LEFT JOIN (SELECT DISTINCT base FROM names WHERE name IS NULL) b
 ON a.stem<>a.base AND char_length(a.stem)>=2 AND a.stem !~ '[0-9]$' AND b.base=a.stem
)
SELECT *,CASE WHEN name='' THEN 'single/'||identity ELSE 'title/'||lower(label) END group_id
FROM resolved;
