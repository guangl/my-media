-- Lock the logical target even when no favorite currently exists. The second
-- statement in the transaction sees the winner of any concurrent insertion.
WITH target AS (
    SELECT mymedia.work_key(library_id,series,year,id) AS identity,
           coalesce(nullif(series,''),fields->>'title',path) AS name
    FROM mymedia.catalog WHERE $1='work' AND id=nullif($2,'')::uuid AND (NOT removed OR NOT $5)
    UNION ALL
    SELECT coalesce(nullif($4,''),lower($3)), $3 WHERE $1<>'work'
    UNION
    SELECT identity, '' FROM mymedia.favorite
    WHERE $1='work' AND NOT $5 AND kind='work' AND item_id=nullif($2,'')::uuid
), stamp AS (
    SELECT CASE WHEN $6::float8=0 THEN clock_timestamp() ELSE to_timestamp($6) END AS moment
), accepted AS (
    INSERT INTO mymedia.favorite_clock AS prev(kind,identity,operated_at)
    SELECT DISTINCT $1,identity,moment FROM target CROSS JOIN stamp
    WHERE moment <= now()+interval '5 minutes'
    ORDER BY identity
    ON CONFLICT(kind,identity) DO UPDATE SET operated_at=excluded.operated_at
    WHERE prev.operated_at<excluded.operated_at
    RETURNING identity
)
SELECT target.identity, target.name, accepted.identity IS NOT NULL AS accepted,
       stamp.moment>now()+interval '5 minutes' AS future
FROM target CROSS JOIN stamp LEFT JOIN accepted USING(identity)
