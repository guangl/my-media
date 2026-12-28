SELECT r.idx, previous.request_provider AS provider, previous.external
FROM (VALUES ($2::integer, $3::text, $4::text, $5::integer, $6::text[], $7::text[]))
 AS r(idx,search_query,media_kind,release_year,source_files,target_ids)
CROSS JOIN LATERAL (
    SELECT h.request_provider,h.external FROM mymedia.harvest h
    WHERE h.library=$1::uuid AND h.status='done' AND h.confirmed
      AND h.search_query=r.search_query AND h.media_kind=r.media_kind AND h.release_year IS NOT DISTINCT FROM r.release_year
      AND h.source_files IS NOT DISTINCT FROM r.source_files
      AND ARRAY(SELECT item_id FROM mymedia.harvest_selection WHERE job_id=h.id ORDER BY position)=r.target_ids::uuid[]
    ORDER BY h.created DESC LIMIT 1
) previous
