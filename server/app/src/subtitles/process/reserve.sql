-- Reserve the exact subtitle job before the no-clobber write. An already
-- covered file is eligible only when its arriving SRT still needs timing.
UPDATE mymedia.subtitle_job j SET stage={{publish_stage}},digest=$2,archive_identity=$7,
    updated=now()
FROM mymedia.review_file f JOIN mymedia.library l ON l.id=f.library_id
JOIN mymedia.catalog_item c ON c.id=f.id
WHERE j.lease=$1::uuid AND j.status='running' AND j.item_id=f.id AND j.version=f.fingerprint
  AND f.path=$3 AND f.problem='' AND l.language=$4 AND j.language=l.language
  AND j.timing_source IS NOT DISTINCT FROM $5 AND j.item_id=$6::uuid
  AND NOT f.root=ANY(l.unavailable)
  AND ($7::text IS NULL OR $7={{reservation|c}})
  AND CASE WHEN j.timing_source IS NULL
      THEN {{needed|f.probe|l.language|j.auto_fill|j.review}}
      ELSE {{timing|j.timing_source|j.auto_fill|j.review|c|f.probe|l.language}}
      END
