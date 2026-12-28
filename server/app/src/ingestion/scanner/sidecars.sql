-- Refresh sidecar availability without probing unchanged video files. Keep
-- Chinese statistics separate from the target language selected by the library.
-- Keep the full inventory out of the catalog join. A hash join that carries
-- a copy per video can spill gigabytes even when no subtitle has changed.
WITH active AS MATERIALIZED (
    SELECT l.language FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
    WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
      AND l.rules_version=$5 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
), inventory AS MATERIALIZED (
    SELECT path,sidecar,target FROM scan_sidecars
), observed AS (
    SELECT c.id,c.path,c.probe_sidecar AS previous,
           c.probe_subtitle_target AS prior_target,
           i.sidecar,CASE WHEN i.target THEN active.language ELSE '' END AS target
    FROM mymedia.catalog_item c CROSS JOIN active
    LEFT JOIN inventory i ON i.path=c.path
    WHERE c.library_id=$3::uuid AND c.root=$4 AND NOT c.removed AND c.probe_present
), changes AS MATERIALIZED (
    SELECT * FROM observed
    WHERE previous IS DISTINCT FROM sidecar OR prior_target IS DISTINCT FROM target
), updated AS (
    UPDATE mymedia.catalog_item c SET
        revision=revision+1,
        probe_sidecar=o.sidecar,probe_subtitle_target=o.target
    FROM changes o WHERE c.id=o.id
      -- A scan may see a new managed file between persist and record, even
      -- after a crash. Only the reservation owner can accept its identity.
      AND NOT EXISTS (
        SELECT FROM mymedia.subtitle_job j
        WHERE o.target<>'' AND o.prior_target IS DISTINCT FROM o.target
          AND j.item_id=c.id AND j.version=c.fingerprint AND j.language=o.target
          AND j.archive_identity IS NOT NULL AND j.digest IS NOT NULL
          AND j.status<>'done' AND j.timing_source IS NULL
          AND c.generated_subtitle_digest IS DISTINCT FROM j.digest
      )
    -- Initializing the marker on legacy rows must not queue a library-wide translation.
    RETURNING o.path,o.prior_target IS NOT NULL OR o.previous IS DISTINCT FROM o.sidecar AS recheck
), changed AS (
    SELECT path FROM updated WHERE recheck
    UNION
    SELECT c.path FROM mymedia.catalog_item c JOIN mymedia.subtitle_job j ON j.item_id=c.id CROSS JOIN active
    WHERE c.library_id=$3::uuid AND c.root=$4 AND NOT c.removed AND j.auto_fill
      AND j.language<>active.language AND j.status NOT IN ('paused','cancelled','running')
)
SELECT path AS data FROM changed
