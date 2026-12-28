-- Only a matching, uncommitted reservation under our current lease can
-- authorize removing an obsolete subtitle after a restart.
SELECT j.digest AS data
FROM mymedia.subtitle_job j JOIN mymedia.catalog c ON c.id=j.item_id
JOIN mymedia.library l ON l.id=c.library_id
WHERE j.item_id=$1::uuid AND j.lease=$2::uuid AND j.status='running'
  AND j.digest=$3 AND j.archive_identity=$4 AND j.version=c.fingerprint
  AND c.path=$5 AND j.language=l.language AND j.language=$6
  AND c.media_info->'generatedSubtitle'->>'digest' IS DISTINCT FROM j.digest
  AND mymedia.subtitle_identity(l,c)<>j.archive_identity
