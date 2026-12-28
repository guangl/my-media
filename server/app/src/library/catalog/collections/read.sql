WITH lib AS (
 SELECT l.id,l.language,coalesce(s.revision,0) revision,coalesce(s.collapsed,true) collapsed
 FROM mymedia.library l LEFT JOIN mymedia.collection_settings s ON s.library_id=l.id
 WHERE l.id=$1::uuid AND NOT retired AND l.kind=@{movie_kind}
), films AS MATERIALIZED (
 SELECT c.id,c.path,@{private_series:c} movie_series,
   CASE WHEN tr.translated=c.meta_movie_series
        THEN nullif(btrim(tr.source_text),'') END original_series,
   coalesce(nullif(c.meta_title,''),c.series) title,
   c.meta_date released,c.meta_poster poster,
   c.problem='' AND NOT c.held AND c.missing_since IS NULL playable,
   @{part:c} part,
   @{set:c} source
 FROM mymedia.catalog_item c JOIN lib ON c.library_id=lib.id
 LEFT JOIN mymedia.catalog_translation tr ON tr.item_id=c.id AND tr.field='movieSeries' WHERE NOT c.removed
), series_names AS (
 SELECT f.*,lower(regexp_replace(normalize(coalesce(original_series,movie_series),NFKC),
                                 '[[:space:]]+', '', 'g')) normalized
 FROM films f WHERE movie_series IS NOT NULL
), series_parts AS (
 -- Providers supply both English and Japanese originals for this series.
 SELECT n.*, @{series_prefix}||md5(@{canonical_series}) group_id,
        @{legacy_series_prefix}||md5(movie_series) old_id
 FROM series_names n WHERE normalized<>''
), legacy AS (
 -- A translated name shared by several originals cannot identify a single edit target.
 SELECT old_id,min(group_id) group_id
 FROM series_parts CROSS JOIN lib WHERE EXISTS(SELECT FROM mymedia.collection_edit e
   WHERE e.library_id=lib.id AND e.group_id=old_id)
 GROUP BY old_id HAVING count(DISTINCT group_id)=1
), sources AS (
 SELECT @{guide}||':'||s.external_id id,s.title,s.summary,s.poster,s.backdrop
 FROM mymedia.collection_source s JOIN lib ON s.language=lib.language
 WHERE EXISTS(SELECT FROM films f WHERE f.source=s.external_id)
 UNION ALL
 SELECT group_id,mode() WITHIN GROUP (ORDER BY movie_series),'',min(poster),''
 FROM series_parts GROUP BY group_id
 UNION ALL
 SELECT group_id,title,'','','' FROM mymedia.collection_edit e JOIN lib ON e.library_id=lib.id
 WHERE group_id LIKE 'manual:%'
), groups AS (
 SELECT s.*,previous.edit_id,coalesce(e.group_id,previous.edit_id) AS edit_key,
        coalesce(e.title,old.title,s.title) display_title,
        coalesce(e.custom,old.custom,false) custom,coalesce(e.hidden,old.hidden,false) hidden
 FROM lib CROSS JOIN sources s
 LEFT JOIN (SELECT group_id,min(old_id) edit_id FROM legacy GROUP BY group_id HAVING count(*)=1) previous
 ON previous.group_id=s.id
 LEFT JOIN mymedia.collection_edit e ON e.library_id=lib.id AND e.group_id=s.id
 LEFT JOIN mymedia.collection_edit old ON e.group_id IS NULL AND old.library_id=lib.id AND old.group_id=previous.edit_id
), parts AS (
 SELECT @{guide}||':'||external_id id,part,title,original_title,released,poster,position
 FROM mymedia.collection_part p JOIN lib USING(language)
 UNION ALL
 SELECT group_id,part,title,NULL,released,poster,NULL FROM series_parts
), members AS (
 SELECT p.* FROM groups g JOIN parts p USING(id) CROSS JOIN lib
 WHERE NOT EXISTS(SELECT FROM mymedia.collection_member m WHERE m.library_id=lib.id AND m.group_id=g.edit_key
   AND m.operation='excluded' AND m.part=p.part)
 UNION ALL
 SELECT g.id,m.part,NULL,NULL,NULL,NULL,m.position FROM groups g CROSS JOIN lib
 JOIN mymedia.collection_member m ON m.library_id=lib.id AND m.operation='added'
 WHERE m.group_id=g.edit_key AND NOT EXISTS(SELECT FROM parts p WHERE p.id=g.id AND p.part=m.part)
), copies AS (
 SELECT part,min(title) title,min(released) released,min(poster) poster
 FROM films GROUP BY part
), resolved AS (
 SELECT m.id,m.part,m.position,m.original_title,coalesce(c.title,m.title,'') title,
    coalesce(nullif(m.released,''),c.released,'') released,coalesce(nullif(c.poster,''),m.poster,'') poster,
    (SELECT min(position) FROM mymedia.collection_member o WHERE o.library_id=lib.id
      AND o.group_id=g.edit_key AND o.operation='order' AND o.part=m.part) pos
 FROM members m JOIN groups g USING(id) LEFT JOIN copies c USING(part) CROSS JOIN lib
 WHERE c.part IS NOT NULL OR m.title IS NOT NULL
)
-- A library may have no groups, and a member may have no local copy.
SELECT lib.revision,lib.collapsed,lib.id::text AS library_id,
       g.id AS group_id,g.edit_id,g.display_title,g.summary,g.poster AS group_poster,
       g.backdrop,g.custom,g.hidden,
       m.part,m.position,m.title,coalesce(m.original_title,'') AS original_title,m.released,m.poster,
       m.released>to_char(current_date,'YYYY-MM-DD') AS future,
       f.id::text AS file_id,f.path,f.playable
FROM lib
LEFT JOIN groups g ON true
LEFT JOIN resolved m ON m.id=g.id
LEFT JOIN films f ON f.part=m.part
ORDER BY g.title,g.id,m.pos NULLS LAST,nullif(m.released,'') NULLS LAST,m.part,m.position,
         f.playable DESC,f.path,f.id
