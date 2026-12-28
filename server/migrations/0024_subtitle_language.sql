-- A queued or completed job belongs to a specific library language. Keep
-- existing controls, leases and digests intact when adding the target.
ALTER TABLE mymedia.subtitle_job ADD COLUMN language text NOT NULL DEFAULT '';
UPDATE mymedia.subtitle_job j SET language=l.language
FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
WHERE j.item_id=c.id;

-- Only Chinese targets can be satisfied by the legacy Chinese frame review.
CREATE FUNCTION mymedia.subtitle_chinese(locale text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT lower(split_part(replace(trim(locale),'_','-'),'-',1))
        IN ('zh','zho','chi','cmn','yue','chs','cht')
$$;

-- A fresh scan records a positive match in subtitleTarget, or the empty string
-- for a missing track. A recovered write still has to verify its own digest.
CREATE FUNCTION mymedia.subtitle_needed(info jsonb, locale text, automatic boolean, review boolean, resuming boolean DEFAULT false)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT info IS NOT NULL
    AND CASE WHEN resuming THEN true
             WHEN info ? 'subtitleTarget' THEN info->>'subtitleTarget' IS DISTINCT FROM locale
             ELSE NOT mymedia.subtitle_chinese(locale)
                  OR (coalesce(info->>'chinese','')<>'yes' AND coalesce(info->>'sidecar','no')<>'yes') END
    AND CASE WHEN automatic OR review THEN
                    info->>'captionReview' IS NULL
                    OR (automatic AND NOT mymedia.subtitle_chinese(locale) AND info->>'captionReview'='autoHard')
             ELSE info->>'captionReview'='missing'
                  AND (resuming OR coalesce(info->>'sidecar','no')<>'unknown')
        END
$$;

-- Subscription handoffs use the device and inode across different mount paths.
CREATE INDEX catalog_subscription_identity ON mymedia.catalog
    ((split_part(fingerprint,':',1)), (split_part(fingerprint,':',2))) WHERE NOT removed;
