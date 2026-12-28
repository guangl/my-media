SELECT h.id,h.batch,h.status,h.output,h.created,h.note,h.failures,h.finished,h.applied,h.search_query AS req_query, h.media_kind AS req_kind, h.release_year AS req_year, h.confirmed AS req_confirmed, h.source_files AS req_source_files, h.request_provider AS req_provider, h.external AS req_external, h.request_languages AS req_languages, h.ai AS req_ai, h.has_export AS req_has_export, h.export_metadata AS req_export_metadata, h.export_raw AS req_export_raw, h.export_nfo AS req_export_nfo, h.export_poster AS req_export_poster, h.export_backdrop AS req_export_backdrop, h.export_stills AS req_export_stills, h.export_portraits AS req_export_portraits, h.export_synopsis AS req_export_synopsis, h.export_ratings AS req_export_ratings, h.export_credits AS req_export_credits, h.export_episodes AS req_export_episodes, h.export_prefix AS req_export_prefix, h.export_directory AS req_export_directory,
 s.title title,s.original_languages languages,
 s.cover_url cover, count(*) over() total
 FROM mymedia.harvest h LEFT JOIN mymedia.harvest_snapshot s ON s.job_id=h.id AND s.position=0 WHERE library=$1::uuid
 AND (coalesce($2,'')='' OR h.batch::text=$2)
 AND (coalesce($3,'')='' OR h.status=$3)
 AND (coalesce($4,'')='' OR h.media_kind=$4)
 AND (coalesce($5,'')='' OR ($5)=ANY(s.original_languages))
 AND (coalesce($6,'')='' OR position(lower($6) in lower(concat_ws(' ',h.search_query,s.title,h.work_id)))>0)
 ORDER BY h.created DESC,h.id LIMIT 30 OFFSET $7::int
