WITH target AS (
    SELECT c.id FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.id=$2::uuid AND NOT c.removed AND l.kind NOT IN ('music','novel','comic')
), added AS (
    INSERT INTO mymedia.bookmark(id,item_id,start_seconds,end_seconds,name,note)
    SELECT $1::uuid,id,$3,$4,$5,$6 FROM target WHERE $7=0 AND NOT $8
    ON CONFLICT DO NOTHING RETURNING id
), edited AS (
    UPDATE mymedia.bookmark SET start_seconds=$3,end_seconds=$4,name=$5,note=$6,
        removed=$8,revision=revision+1
    WHERE id=$1::uuid AND item_id IN (SELECT id FROM target)
        AND revision=$7 AND NOT removed RETURNING id
)
SELECT CASE
    WHEN EXISTS(SELECT FROM added) OR EXISTS(SELECT FROM edited) THEN 'changed'
    WHEN NOT EXISTS(SELECT FROM target) THEN 'missing'
    WHEN EXISTS(SELECT FROM mymedia.bookmark WHERE id=$1::uuid AND item_id=$2::uuid
        AND removed=$8 AND revision=$7+1 AND start_seconds=$3 AND end_seconds=$4
        AND name=$5 AND note=$6) THEN 'replay'
    ELSE 'conflict'
END AS data
