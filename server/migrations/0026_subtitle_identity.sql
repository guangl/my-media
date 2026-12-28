-- The file and the accepted catalogue identity are one write receipt. Jobs
-- reserved before this upgrade only have a file digest and keep that behaviour.
ALTER TABLE mymedia.subtitle_job ADD COLUMN archive_identity text
    CHECK (archive_identity IS NULL OR archive_identity ~ '^[0-9a-f]{64}$');

-- Path and content digests of rejected sidecars must survive a crash between
-- the no-clobber write and publication. Never persist the sidecar text here.
ALTER TABLE mymedia.subtitle_job ADD COLUMN reserved_rejections jsonb
    CHECK (reserved_rejections IS NULL OR jsonb_typeof(reserved_rejections)='object');

-- Keep a fixed-size comparison key, not a second copy of the title or aliases.
-- Changes to artwork, unrelated locks and collection timestamps are harmless.
CREATE FUNCTION mymedia.subtitle_identity(l mymedia.library, c mymedia.catalog)
RETURNS text LANGUAGE sql STABLE STRICT PARALLEL SAFE AS $$
    SELECT encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,c.provider,c.external_id,c.year,c.season,c.episode,
        c.fields->>'title',c.fields->>'original',c.fields->>'date',
        ('title'=ANY(c.locked) OR c.fields->'_verifiedTitle' IS DISTINCT FROM 'true'::jsonb)::text,
        ('original'=ANY(c.locked) OR c.fields->'_verifiedOriginal' IS DISTINCT FROM 'true'::jsonb)::text
    ]::text,'UTF8')),'hex')
$$;
