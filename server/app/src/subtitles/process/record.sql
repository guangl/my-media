-- Recheck the lease and locale even for writes recovered after an interruption.
UPDATE mymedia.catalog f SET revision=f.revision+1,
    media_info=f.media_info||jsonb_build_object('subtitleTarget',l.language,
        'generatedSubtitle',jsonb_strip_nulls(jsonb_build_object(
           'tag',$5::text,'digest',j.digest,'timingSource',j.timing_source,
           'rejectedSources',j.reserved_rejections)))
        || CASE WHEN $6 THEN jsonb_build_object('sidecar','yes')
                WHEN $9 THEN jsonb_build_object('sidecar','no')
                ELSE '{}'::jsonb END
FROM mymedia.subtitle_job j, mymedia.library l
WHERE j.lease=$1::uuid AND j.status='running' AND f.id=j.item_id AND f.fingerprint=j.version
  AND f.path=$2 AND NOT f.removed AND NOT f.held AND f.missing_since IS NULL AND f.problem=''
  AND f.library_id=l.id AND l.language=$3 AND j.language=l.language AND j.digest=$4
  AND j.timing_source IS NOT DISTINCT FROM $7 AND j.item_id=$8::uuid
  AND NOT l.retired AND f.root=ANY(l.roots) AND NOT f.root=ANY(l.unavailable)
  AND j.archive_identity IS NOT DISTINCT FROM $10::text
  AND ($10::text IS NULL OR $10=mymedia.subtitle_identity(l,f))
  AND CASE WHEN j.timing_source IS NULL
      THEN mymedia.subtitle_needed(f.media_info,l.language,j.auto_fill,j.review,true)
      ELSE mymedia.subtitle_timing(j.timing_source,j.auto_fill,j.review,
          l.provider='av' OR f.provider='av' OR f.root LIKE '%/.private-video',f.media_info,l.language)
      END
