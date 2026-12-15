WITH anchor AS (
 SELECT mymedia.cut_key(c.library_id,c.path,c.manual_cut) k
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE library_id=$1::uuid AND c.id=$2::uuid AND NOT removed AND NOT retired
 AND kind IN ('movie','series','anime','documentary')
), versions AS (
 SELECT c.id,c.path,c.revision::text,c.manual_cut IS NOT NULL AS manual,
   c.problem='' AND NOT c.held AND c.missing_since IS NULL AND c.root=ANY(l.roots)
     AND NOT c.root=ANY(l.unavailable) AS playable,
   c.media_info AS info, c.technical, p.chosen,
   CASE WHEN split_part(c.fingerprint,':',3) ~ '^[0-9]{1,18}$'
        THEN split_part(c.fingerprint,':',3)::bigint END AS bytes
 FROM anchor a JOIN mymedia.catalog c ON mymedia.cut_key(c.library_id,c.path,c.manual_cut)=a.k
 JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.preferred_version p ON p.item_id=c.id AND p.device=$3
 WHERE c.library_id=$1::uuid AND NOT c.removed
)
SELECT row_to_json(v)::text data FROM versions v ORDER BY chosen DESC NULLS LAST,path,id
