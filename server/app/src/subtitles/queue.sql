WITH selected AS (
 SELECT DISTINCT * FROM jsonb_to_recordset($2::jsonb) q(id uuid, revision bigint)
), eligible AS (
 SELECT f.id,f.fingerprint,l.language FROM mymedia.review_file f
 JOIN mymedia.library l ON l.id=f.library_id
 LEFT JOIN selected ON selected.id=f.id AND selected.revision=f.revision
 WHERE f.library_id=$1::uuid AND f.problem=''
 AND ($5='' OR EXISTS(SELECT FROM mymedia.catalog_card x WHERE x.id=f.id AND x.identity=$5 AND ($6='' OR x.season=$6))) AND ($3 OR selected.id IS NOT NULL)
 AND mymedia.subtitle_needed(f.media_info,l.language,false,$4)
)
INSERT INTO mymedia.subtitle_job AS j(item_id,version,status,review,language)
SELECT id,fingerprint,'queued',$4,language FROM eligible ORDER BY id
ON CONFLICT(item_id) DO UPDATE SET status='queued',auto_fill=false,version=excluded.version,review=excluded.review,
 language=excluded.language,updated=now(),lease=NULL,stage='',detail='',digest=NULL,archive_identity=NULL,reserved_rejections=NULL,timing_source=NULL
WHERE j.status NOT IN ('queued','running','paused') OR j.version<>excluded.version
