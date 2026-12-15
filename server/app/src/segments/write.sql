WITH requested AS (
 SELECT * FROM jsonb_to_recordset($2::jsonb) x(id uuid,version text,revision bigint,edits jsonb)
), valid AS MATERIALIZED (
 SELECT c.id,c.library_id,c.series,c.year,q.version,q.edits FROM requested q
 JOIN mymedia.catalog c ON c.id=q.id AND c.fingerprint=q.version AND c.revision=q.revision
 WHERE NOT c.removed ORDER BY c.id FOR SHARE OF c
), saved AS (
 INSERT INTO mymedia.skip_policy(library_id,series,year,revision,opening,ending)
 SELECT library_id,series,year,1,$4,$5 FROM valid WHERE id=$1::uuid
 AND (SELECT count(*) FROM valid)=jsonb_array_length($2::jsonb)
 AND ($3=0 OR EXISTS(SELECT 1 FROM mymedia.skip_policy p WHERE p.library_id=valid.library_id
 AND p.series=valid.series AND p.year=valid.year AND p.revision=$3))
 ON CONFLICT(library_id,series,year) DO UPDATE SET revision=mymedia.skip_policy.revision+1,
 opening=excluded.opening,ending=excluded.ending WHERE mymedia.skip_policy.revision=$3
 RETURNING library_id,series,year
)
INSERT INTO mymedia.skip_marks(item_id,version,marks)
SELECT id,version,edits FROM valid JOIN saved USING(library_id,series,year)
ON CONFLICT(item_id,version) DO UPDATE SET marks=excluded.marks
