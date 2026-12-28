WITH requested(id,version,revision) AS (
 VALUES ($5::uuid, $6::text, $7::bigint)
), valid AS MATERIALIZED (
 SELECT c.id,c.library_id,c.series,c.year FROM requested q
 JOIN mymedia.catalog_item c ON c.id=q.id AND c.fingerprint=q.version AND c.revision=q.revision
 WHERE NOT c.removed ORDER BY c.id FOR SHARE OF c
)
 INSERT INTO mymedia.skip_policy(library_id,series,year,revision,opening,ending)
 SELECT library_id,series,year,1,$3,$4 FROM valid WHERE id=$1::uuid
 AND (SELECT count(*) FROM valid)=(SELECT count(*) FROM requested)
 AND ($2::bigint=0 OR EXISTS(SELECT 1 FROM mymedia.skip_policy p WHERE p.library_id=valid.library_id
 AND p.series=valid.series AND p.year=valid.year AND p.revision=$2::bigint))
 ON CONFLICT(library_id,series,year) DO UPDATE SET revision=mymedia.skip_policy.revision+1,
 opening=excluded.opening,ending=excluded.ending WHERE mymedia.skip_policy.revision=$2::bigint
