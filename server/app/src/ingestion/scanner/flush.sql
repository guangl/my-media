WITH plans(path,source,series,year,new_id,note,fp,season,episode,info,problem,probe_present,has_segments,has_tracks,prior_id,refresh,
    probe_video,probe_resolution,probe_container,probe_range,probe_hdr,probe_mandarin,probe_chinese,probe_sidecar,probe_atmos,probe_caption_review,probe_subtitle_target,probe_pixel_format,probe_video_profile,probe_frame_rate,probe_hdr_format,probe_duration,probe_width,probe_height,probe_bitrate,probe_video_bitrate,probe_file_bytes,probe_audio,probe_track_labels,keep_claim,preserve) AS (
 VALUES ($6::text, $7::text, $8::text, $9::text, $10::uuid, $11::text, $12::text, $13::text, $14::text, $15::text, $16::text, $17::boolean, $18::boolean, $19::boolean, $20::uuid, $21::boolean, $22::text, $23::text, $24::text, $25::text, $26::text, $27::text, $28::text, $29::text, $30::text, $31::text, $32::text, $33::text, $34::text, $35::text, $36::text, $37::float8, $38::integer, $39::integer, $40::bigint, $41::bigint, $42::bigint, $43::text[], $44::text[], $45::boolean, $46::boolean)
), valid AS (
    SELECT s.id,l.provider,l.kind,s.trigger_kind FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
    WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
    AND l.rules_version=$5::bigint AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
)
INSERT INTO mymedia.catalog_item AS c(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,refresh_at,note,probe_present,has_segments,has_tracks,id,
    probe_video,probe_resolution,probe_container,probe_range,probe_hdr,probe_mandarin,probe_chinese,probe_sidecar,probe_atmos,probe_caption_review,probe_subtitle_target,probe_pixel_format,probe_video_profile,probe_frame_rate,probe_hdr_format,probe_duration,probe_width,probe_height,probe_bitrate,probe_video_bitrate,probe_file_bytes,probe_audio,probe_track_labels)
SELECT $3::uuid,$4,p.path,p.fp,p.series,p.season,p.episode,p.year,p.info,p.problem,p.source,
    CASE WHEN p.refresh THEN now() END,p.note,p.probe_present,p.has_segments,p.has_tracks,p.new_id,
    p.probe_video,p.probe_resolution,p.probe_container,p.probe_range,p.probe_hdr,p.probe_mandarin,p.probe_chinese,p.probe_sidecar,p.probe_atmos,p.probe_caption_review,p.probe_subtitle_target,p.probe_pixel_format,p.probe_video_profile,p.probe_frame_rate,p.probe_hdr_format,p.probe_duration,p.probe_width,p.probe_height,p.probe_bitrate,p.probe_video_bitrate,p.probe_file_bytes,p.probe_audio,p.probe_track_labels
FROM valid v CROSS JOIN plans p
ON CONFLICT(library_id,path) DO UPDATE SET
    receipt_tag=CASE WHEN c.fingerprint=excluded.fingerprint THEN c.receipt_tag END,
    receipt_timing=CASE WHEN c.fingerprint=excluded.fingerprint THEN c.receipt_timing END,
    generated_subtitle_digest=CASE WHEN c.fingerprint=excluded.fingerprint THEN c.generated_subtitle_digest END,
    probe_present=excluded.probe_present, has_segments=excluded.has_segments,
    probe_video=excluded.probe_video,
    probe_resolution=excluded.probe_resolution,
    probe_container=excluded.probe_container,
    probe_range=excluded.probe_range,
    probe_hdr=excluded.probe_hdr,
    probe_mandarin=excluded.probe_mandarin,
    probe_chinese=excluded.probe_chinese,
    probe_sidecar=excluded.probe_sidecar,
    probe_atmos=excluded.probe_atmos,
    probe_caption_review=CASE WHEN c.fingerprint=excluded.fingerprint THEN coalesce(c.probe_caption_review,excluded.probe_caption_review) ELSE excluded.probe_caption_review END,
    probe_subtitle_target=excluded.probe_subtitle_target,
    probe_pixel_format=excluded.probe_pixel_format,
    probe_video_profile=excluded.probe_video_profile,
    probe_frame_rate=excluded.probe_frame_rate,
    probe_hdr_format=excluded.probe_hdr_format,
    probe_duration=excluded.probe_duration,
    probe_width=excluded.probe_width,
    probe_height=excluded.probe_height,
    probe_bitrate=excluded.probe_bitrate,
    probe_video_bitrate=excluded.probe_video_bitrate,
    probe_file_bytes=excluded.probe_file_bytes,
    probe_audio=excluded.probe_audio,
    probe_track_labels=excluded.probe_track_labels,
    has_tracks=excluded.has_tracks,
    fingerprint=excluded.fingerprint,technical=excluded.technical,
    series=excluded.series,season=excluded.season,episode=excluded.episode,year=excluded.year,
    root=excluded.root,problem=excluded.problem,removed=false,missing_since=NULL,held=false,
    (claim,refresh_at,note,thumbnail,revision)=(
      SELECT CASE WHEN p.keep_claim THEN c.claim END,
             CASE WHEN p.preserve THEN c.refresh_at ELSE excluded.refresh_at END,
             CASE WHEN p.preserve THEN c.note ELSE '' END,
             CASE WHEN p.preserve THEN c.thumbnail ELSE '' END,
             CASE WHEN p.keep_claim THEN c.revision ELSE c.revision+1 END
      FROM plans p WHERE p.path=c.path)
-- Reject a concurrent insertion after the metadata module saw an empty slot.
WHERE c.id=(SELECT p.prior_id FROM plans p WHERE p.path=c.path)
RETURNING c.path,c.id
