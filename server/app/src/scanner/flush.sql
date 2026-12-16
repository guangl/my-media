WITH valid AS (
    SELECT s.id,l.provider,l.kind FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
    WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
    AND l.rules_version=$6 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
)
INSERT INTO mymedia.catalog AS c(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,refresh_at,contents,media_info)
SELECT $3::uuid,$4,x.path,x.fp,x.title,x.season,x.episode,x.year,x.info,x.problem,v.provider,
    CASE WHEN x.problem='' AND v.kind NOT IN ('music','novel','comic') THEN now() END,x.contents,x.media_info
FROM valid v CROSS JOIN jsonb_to_recordset($5::jsonb) AS x(path text,fp text,title text,season text,episode text,year text,info text,problem text,contents jsonb,media_info jsonb)
ON CONFLICT(library_id,path) DO UPDATE SET
    media_info=CASE WHEN c.fingerprint=excluded.fingerprint AND c.media_info ? 'captionReview'
        THEN excluded.media_info||jsonb_build_object('captionReview',c.media_info->'captionReview')
        ELSE excluded.media_info END,contents=excluded.contents,fingerprint=excluded.fingerprint,technical=excluded.technical,
    series=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'series'=ANY(c.locked) THEN excluded.series ELSE c.series END,
    season=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'season'=ANY(c.locked) THEN excluded.season ELSE c.season END,
    episode=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'episode'=ANY(c.locked) THEN excluded.episode ELSE c.episode END,
    year=CASE WHEN c.fingerprint LIKE '%:kind' AND NOT 'year'=ANY(c.locked) THEN excluded.year ELSE c.year END,
    root=excluded.root,problem=excluded.problem,removed=false,missing_since=NULL,held=false,
    -- Backfilling an unchanged file must not disturb metadata work or its revision.
    (claim,refresh_at,note,thumbnail,revision)=(
      SELECT CASE WHEN backfill THEN c.claim END,
             CASE WHEN backfill THEN c.refresh_at ELSE excluded.refresh_at END,
             CASE WHEN backfill THEN c.note ELSE '' END,
             CASE WHEN backfill THEN c.thumbnail ELSE '' END,
             CASE WHEN backfill THEN c.revision ELSE c.revision+1 END
      FROM (SELECT (c.media_info IS NULL OR c.problem='') AND c.fingerprint=excluded.fingerprint
              AND c.problem=excluded.problem AND NOT c.removed AND NOT c.held
              AND c.missing_since IS NULL AS backfill) flags)
