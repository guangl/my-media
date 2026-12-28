-- Refresh sidecar availability without probing unchanged video files. Keep
-- Chinese statistics separate from the target language selected by the library.
-- Parse the inventory once per scan, even with a generic prepared plan.
WITH active AS MATERIALIZED (
    SELECT l.language,$5::jsonb AS inventory FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
    WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
      AND l.rules_version=$6 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
), observed AS (
    SELECT c.id,c.path,c.media_info->>'sidecar' AS previous,
           c.media_info->>'subtitleTarget' AS prior_target,
           active.inventory->c.path->>'sidecar' AS sidecar,
           CASE WHEN (active.inventory->c.path->>'target')::boolean THEN active.language ELSE '' END AS target
    FROM mymedia.catalog c CROSS JOIN active
    WHERE c.library_id=$3::uuid AND c.root=$4 AND NOT c.removed AND c.media_info IS NOT NULL
), updated AS (
    UPDATE mymedia.catalog c SET
        revision=revision+1,
        media_info=(CASE WHEN o.sidecar IS NULL THEN c.media_info-'sidecar'
                    ELSE c.media_info||jsonb_build_object('sidecar',o.sidecar) END)
                    ||jsonb_build_object('subtitleTarget',o.target)
    FROM observed o WHERE c.id=o.id
      AND (o.previous IS DISTINCT FROM o.sidecar OR o.prior_target IS DISTINCT FROM o.target)
    -- Initializing the marker on legacy rows must not queue a library-wide translation.
    RETURNING o.path,o.prior_target IS NOT NULL OR o.previous IS DISTINCT FROM o.sidecar AS recheck
), changed AS (
    SELECT path FROM updated WHERE recheck
    UNION
    SELECT c.path FROM mymedia.catalog c JOIN mymedia.subtitle_job j ON j.item_id=c.id CROSS JOIN active
    WHERE c.library_id=$3::uuid AND c.root=$4 AND NOT c.removed AND j.auto_fill
      AND j.language<>active.language AND j.status NOT IN ('paused','cancelled','running')
)
SELECT coalesce(json_agg(json_build_object('path',path)),'[]')::text AS data FROM changed
