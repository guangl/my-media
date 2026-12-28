-- Recheck the lease and locale even for writes recovered after an interruption.
UPDATE mymedia.catalog_item f SET revision=f.revision+1,
    probe_subtitle_target=l.language,
    probe_sidecar=CASE WHEN $6 THEN 'yes' WHEN $9 THEN 'no' ELSE f.probe_sidecar END,
    receipt_tag=$5,generated_subtitle_digest=$4,receipt_timing=$7
FROM mymedia.subtitle_job j, mymedia.library l
WHERE j.lease=$1::uuid AND j.status='running' AND f.id=j.item_id AND f.fingerprint=j.version
  AND f.path=$2 AND NOT f.removed AND NOT f.held AND f.missing_since IS NULL AND f.problem=''
  AND f.library_id=l.id AND l.language=$3 AND j.language=l.language AND j.digest=$4
  AND j.timing_source IS NOT DISTINCT FROM $7 AND j.item_id=$8::uuid
  AND NOT l.retired AND f.root=ANY(l.roots) AND NOT f.root=ANY(l.unavailable)
  AND j.archive_identity IS NOT DISTINCT FROM $10::text
  AND ($10::text IS NULL OR $10={{reservation|f}})
  AND CASE WHEN j.timing_source IS NULL
      THEN {{needed|f.probe|l.language|j.auto_fill|j.review|true}}
      ELSE {{timing|j.timing_source|j.auto_fill|j.review|f|f.probe|l.language}}
      END
