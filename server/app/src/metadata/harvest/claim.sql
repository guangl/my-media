WITH gate AS MATERIALIZED (SELECT mymedia.in_window('metadata') AND mymedia.work_claim('metadata',$1) locked), due AS (
 SELECT h.id FROM mymedia.harvest h,gate WHERE gate.locked AND h.due<=now()
 AND (
   ($2 AND status IN ('queued','running'))
   OR (output='pending' AND (
     $2 OR (export_poster IS NOT TRUE AND export_backdrop IS NOT TRUE
            AND export_stills IS NOT TRUE AND coalesce(cardinality(export_portraits),0)=0)
   ))
 )
 ORDER BY h.due,h.created,h.id LIMIT 1 FOR UPDATE OF h SKIP LOCKED
)
UPDATE mymedia.harvest h SET status=CASE WHEN h.status='done' THEN 'done' ELSE 'running' END,claim=gen_random_uuid(),due=now()+interval '2 minutes'
FROM due WHERE h.id=due.id
RETURNING h.id, h.claim, h.search_query AS req_query, h.media_kind AS req_kind, h.release_year AS req_year, h.confirmed AS req_confirmed, h.source_files AS req_source_files, h.request_provider AS req_provider, h.external AS req_external, h.request_languages AS req_languages, h.ai AS req_ai, h.has_export AS req_has_export, h.export_metadata AS req_export_metadata, h.export_raw AS req_export_raw, h.export_nfo AS req_export_nfo, h.export_poster AS req_export_poster, h.export_backdrop AS req_export_backdrop, h.export_stills AS req_export_stills, h.export_portraits AS req_export_portraits, h.export_synopsis AS req_export_synopsis, h.export_ratings AS req_export_ratings, h.export_credits AS req_export_credits, h.export_episodes AS req_export_episodes, h.export_prefix AS req_export_prefix, h.export_directory AS req_export_directory, h.library, h.output
