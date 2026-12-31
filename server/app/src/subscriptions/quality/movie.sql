SELECT c.id AS "itemId", l.kind, c.season, c.episode,
 coalesce(c.meta_genres,'') AS genres,
 coalesce(c.probe_chinese='yes',false) AS chinese, c.probe_height AS height,
 substr(c.path,length(rtrim(c.root,'/'))+2) AS relative,
 c.meta_title AS title,c.series,
 coalesce(c.meta_original,'') AS "originalTitle",
 c.meta_date AS date,c.year, c.provider||':'||c.external_id AS ref,
 c.fingerprint, c.path, c.manual_cut IS NOT NULL AS "separateCut",l.language AS "subtitleLanguage",
 (SELECT max(position) FROM mymedia.resume WHERE item_id=c.id) AS "resumePosition",
 (SELECT count(*) FROM mymedia.resume WHERE item_id=c.id) AS "resumeCount",
 mapped.bangumi AS "qualityBgm", mapped.number AS "qualityNumber",
 mapped.season AS "qualitySeason", mapped.local_number AS "qualityLocal",
 mapped.title AS "qualityTitle", mapped.original AS "qualityOriginal"
FROM mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
-- One unambiguous, reversible episode link. Never approximate a split,
-- compilation or special by looking up a season alone.
-- Some catalogues split seasons that the episode guide numbers continuously.
-- Only a current fingerprint and matching broadcast date can bridge the two.
LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
LEFT JOIN LATERAL (
 SELECT min(a.bangumi) AS bangumi,min(b.number) AS number,
        min(t.season) AS season,
        bool_and(t.season::text<>c.season AND NOT EXISTS (
          SELECT FROM mymedia.anime_broadcast local_ep
          WHERE local_ep.subject=b.subject AND local_ep.number=CASE
            WHEN c.episode ~ '^[1-9][0-9]{0,3}$' THEN c.episode::integer END
        )) AS local_number,
        min(ac.title) AS title,min(ac.original) AS original
 FROM mymedia.episode_target t
 JOIN mymedia.anime_episode a USING(bangumi_episode)
 LEFT JOIN mymedia.anime_broadcast b ON b.subject=a.bangumi AND b.id=a.bangumi_episode
 LEFT JOIN mymedia.anime_catalog ac ON ac.subject=a.bangumi
 WHERE l.kind=@{archive_kind} AND c.provider=@{guide} AND t.kind=@{guide_kind}
   AND t.tmdb_id=CASE WHEN c.external_id ~ '^[1-9][0-9]{0,8}$' THEN c.external_id::integer END
   AND c.season ~ '^[1-9][0-9]{0,2}$' AND c.episode ~ '^[1-9][0-9]{0,3}$'
   AND ((t.season=CASE WHEN c.season ~ '^[1-9][0-9]{0,2}$' THEN c.season::integer END
         AND t.episode=CASE WHEN c.episode ~ '^[1-9][0-9]{0,3}$' THEN c.episode::integer END)
     OR (i.bangumi_episode=t.bangumi_episode AND i.air=b.air
       AND t.season=1 AND t.episode=b.number AND c.season<>'1'
       AND t.episode>CASE WHEN c.episode ~ '^[1-9][0-9]{0,3}$' THEN c.episode::integer END
       AND (i.verified_tmdb_id IS NULL OR
         (i.verified_kind=t.kind AND i.verified_tmdb_id=t.tmdb_id
          AND i.verified_season=t.season AND i.verified_episode=t.episode))))
 HAVING count(*)=1 AND min(b.number)>0 AND min(b.number)=trunc(min(b.number))
   AND bool_and(NOT EXISTS (SELECT FROM mymedia.episode_target other
     WHERE other.bangumi_episode=t.bangumi_episode AND other.position<>t.position))
   AND bool_and(NOT EXISTS (SELECT FROM mymedia.anime_broadcast dup
     WHERE dup.subject=b.subject AND dup.number=b.number AND dup.id<>b.id))
) mapped ON true
WHERE c.id=$1::uuid AND @{quality_scope}
  AND NOT l.retired AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL
  AND c.problem='' AND c.note<>@{pending_intake}
  AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
  AND starts_with(c.path,rtrim(c.root,'/')||'/')
  AND EXISTS (SELECT FROM mymedia.media_file f JOIN mymedia.edition e ON e.id=f.edition_id
              WHERE f.path=c.path AND e.media_id=c.id)
