WITH requested(id,revision) AS (VALUES ($6::uuid, $7::bigint)), selected AS (
 SELECT DISTINCT * FROM requested
), eligible AS (
 SELECT f.id,f.fingerprint,l.language FROM mymedia.review_file f
 JOIN mymedia.library l ON l.id=f.library_id
 LEFT JOIN selected ON selected.id=f.id AND selected.revision=f.revision
 WHERE f.library_id=$1::uuid AND f.problem=''
 AND ($4='' OR EXISTS(SELECT FROM mymedia.catalog_card x WHERE x.id=f.id AND @{id:x}=$4 AND ($5='' OR x.season=$5))) AND ($2 OR selected.id IS NOT NULL)
 AND {{needed|f.probe|l.language|false|$3}}
)
INSERT INTO mymedia.subtitle_job AS j(item_id,version,status,review,language)
SELECT id,fingerprint,'queued',$3,language FROM eligible ORDER BY id
ON CONFLICT(item_id) DO UPDATE SET status='queued',auto_fill=false,version=excluded.version,review=excluded.review,
 language=excluded.language,updated=now(),lease=NULL,stage='',detail='',digest=NULL,archive_identity=NULL,timing_source=NULL
WHERE j.status NOT IN ('queued','running','paused') OR j.version<>excluded.version
