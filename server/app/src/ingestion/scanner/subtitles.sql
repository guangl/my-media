-- A sidecar-only rescan can revisit an automatic job but cannot convert a
-- historical file or a manual review into an automatic translation.
WITH arrivals(path,arrival,previous_fp,timing_source,upgrade_from) AS (
 VALUES ($7::text, $8::boolean, $9::text, $10::text, $11::text)
), files AS (
 SELECT f.id,f.fingerprint,f.probe_present,f.probe_subtitle_target,f.probe_chinese,f.probe_sidecar,f.probe_caption_review,l.language,
        {{private|c}} AS private,
        coalesce(f.probe_subtitle_target=l.language,false) AS covered,
        CASE WHEN {{arrival}} THEN b.timing_source END AS source,
        {{intake}} AS intake
 FROM arrivals b
 JOIN mymedia.review_file f ON f.library_id=$2::uuid AND f.path=b.path
 JOIN mymedia.catalog_item c ON c.id=f.id
 JOIN mymedia.library l ON l.id=f.library_id
 JOIN mymedia.scan sc ON sc.library_id=l.id AND sc.id=$1::uuid
 LEFT JOIN mymedia.subtitle_job old ON old.item_id=f.id
 WHERE f.root=$3 AND f.problem='' AND {{revisit}}
), policies AS (
 SELECT *, {{automatic}} AS automatic
 FROM files
), decisions AS (
 SELECT *,CASE WHEN {{timing|source|automatic|false|private|probe|language}}
               THEN source END AS timing_source
 FROM policies
)
-- Only a fresh, explicitly identified SRT needs timing work. Other covered
-- arrivals still retain ownership for a lost track or a later language change.
INSERT INTO mymedia.subtitle_job AS j(item_id,version,status,review,auto_fill,language,detail,timing_source)
SELECT id,fingerprint,CASE WHEN {{completed}} THEN 'done' ELSE 'queued' END,
       {{review}},automatic,language,
       CASE WHEN {{completed}} THEN {{covered_detail}} ELSE '' END,timing_source
FROM decisions
WHERE {{enqueue}}
ORDER BY id ON CONFLICT(item_id) DO UPDATE SET
  status=excluded.status,review=excluded.review,auto_fill=excluded.auto_fill,language=excluded.language,
  retry_at=NULL,failures=0,version=excluded.version,updated=now(),lease=NULL,stage='',detail=excluded.detail,
  digest=NULL,archive_identity=NULL,timing_source=excluded.timing_source,attempt=0,progress=0
WHERE {{replace}}
