-- Only a newly imported, unambiguous SRT can opt into timing correction.
-- Existing jobs keep their language, ownership, write receipt and lease.
ALTER TABLE mymedia.subtitle_job ADD COLUMN timing_source text
    CHECK (timing_source IS NULL OR timing_source ~ '^[0-9a-f]{64}$');

CREATE FUNCTION mymedia.subtitle_timing(source text, automatic boolean, review boolean,
                                        private_item boolean, info jsonb, locale text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
 SELECT coalesce(source ~ '^[0-9a-f]{64}$' AND automatic AND NOT review AND NOT private_item
                 AND info->>'subtitleTarget'=locale
                 AND mymedia.subtitle_needed(info,locale,automatic,review,true),false)
$$;
