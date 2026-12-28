WITH changed AS (
 UPDATE mymedia.harvest h SET
    status=CASE WHEN $7 THEN coalesce(before_pause,$3) ELSE $3 END,
    before_pause=CASE WHEN status=ANY($6) THEN status END,
    claim=NULL,due=now(),failures=CASE WHEN $8 THEN 0 ELSE failures END
 WHERE library=$1::uuid AND (h.id=$2::uuid OR ($2::uuid IS NULL AND h.batch::text=$4))
 AND (status=ANY($5) OR (status=$9 AND failures>0))
 RETURNING h.id
) SELECT count(*) AS count FROM changed
