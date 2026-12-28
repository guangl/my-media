WITH chosen AS (
 SELECT h.*,gen_random_uuid() new_id FROM mymedia.harvest h WHERE library=$1::uuid AND h.media_kind<>@{private}
 AND (id=$2::uuid OR id=ANY($5::text[]::uuid[])) AND status IN (@{correctable}) FOR UPDATE OF h
), revised AS (
 UPDATE mymedia.harvest h SET request_provider=$3,external=$4,confirmed=true,status='queued',note='',due=now(),failures=0
 FROM chosen c WHERE h.id=c.id AND c.status NOT IN (@{copy}) RETURNING h.id
), cleared AS (
 DELETE FROM mymedia.harvest_choice WHERE job_id IN (SELECT id FROM revised)
), reset AS (
 DELETE FROM mymedia.request_property WHERE id IN (SELECT id FROM revised) AND path[1] IN ('provider','external','confirmed')
), rerun AS (
 INSERT INTO mymedia.harvest(id,batch,library,search_query,media_kind,release_year,confirmed,source_files,request_provider,external,request_languages,ai,has_export,export_metadata,export_raw,export_nfo,export_poster,export_backdrop,export_stills,export_portraits,export_synopsis,export_ratings,export_credits,export_episodes,export_prefix,export_directory)
 SELECT new_id,batch,library,search_query,media_kind,release_year,true,source_files,$3,$4,request_languages,ai,has_export,export_metadata,export_raw,export_nfo,export_poster,export_backdrop,export_stills,export_portraits,export_synopsis,export_ratings,export_credits,export_episodes,export_prefix,export_directory FROM chosen WHERE status IN (@{copy}) RETURNING id
), extras AS (
 INSERT INTO mymedia.request_property
 SELECT r.id,p.ordinal,p.path,p.kind,p.string_value,p.number_value,p.boolean_value
 FROM chosen c JOIN rerun r ON r.id=c.new_id JOIN mymedia.request_property p ON p.id=c.id
 WHERE p.path[1] NOT IN ('provider','external','confirmed')
), copied AS (
 INSERT INTO mymedia.harvest_selection
 SELECT r.id,s.position,s.item_id,s.revision FROM chosen c JOIN rerun r ON r.id=c.new_id
 JOIN mymedia.harvest_selection s ON s.job_id=c.id
)
SELECT (SELECT count(*) FROM revised)+(SELECT count(*) FROM rerun) AS count
