SELECT c.id AS "itemId", l.kind, c.season, c.episode,
 coalesce(c.meta_genres,'') AS genres,
 coalesce(c.probe_chinese='yes',false) AS chinese, c.probe_height AS height,
 substr(c.path,length(rtrim(c.root,'/'))+2) AS relative,
 c.meta_title AS title,c.series,
 coalesce(c.meta_original,'') AS "originalTitle",
 c.meta_date AS date,c.year, c.provider||':'||c.external_id AS ref,
 c.fingerprint, c.path
FROM mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
WHERE c.id=$1::uuid AND @{quality_scope}
  AND NOT l.retired AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL
  AND c.problem='' AND c.note<>@{pending_intake}
  AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
  AND starts_with(c.path,rtrim(c.root,'/')||'/')
  AND EXISTS (SELECT FROM mymedia.media_file f JOIN mymedia.edition e ON e.id=f.edition_id
              WHERE f.path=c.path AND e.media_id=c.id)
