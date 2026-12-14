-- Capture the watermark before walking the catalog. Concurrent changes after it
-- replay even when a new UUID sorts before an already visited snapshot page.
WITH state AS (
 SELECT watermark, ($1 < 0 OR $1>watermark OR ($1>0 AND NOT EXISTS (
   SELECT FROM mymedia.outbox WHERE published=$1 AND event_id::text=$2))) AS reset
 FROM mymedia.publish_state WHERE singleton
), cursor_state AS (
 SELECT reset, CASE WHEN reset THEN watermark ELSE $1 END AS seq,
   CASE WHEN reset THEN '' ELSE $3 END AS last_id FROM state
), snapshot AS (
 -- Scalar lookups give PostgreSQL one-time branch guards and index bounds.
 -- A cross join can scan both indexes from their beginning on every page.
 SELECT id::text AS item FROM mymedia.catalog
 WHERE (SELECT last_id<>'-' FROM cursor_state) AND NOT removed
 AND id>coalesce(nullif(nullif((SELECT last_id FROM cursor_state),'-'),'')::uuid,'00000000-0000-0000-0000-000000000000'::uuid)
 ORDER BY id LIMIT 51
), changes AS (
 SELECT object_id::text AS item,published FROM mymedia.outbox
 WHERE (SELECT last_id='-' FROM cursor_state) AND published>(SELECT seq FROM cursor_state) ORDER BY published LIMIT 51
), batch AS (
 SELECT reset,last_id<>'-' AS snapshot,
 CASE WHEN last_id<>'-' THEN ARRAY(SELECT item FROM snapshot ORDER BY item LIMIT 50)
      ELSE ARRAY(SELECT item FROM changes ORDER BY published LIMIT 50) END AS ids,
 CASE WHEN last_id<>'-' THEN (SELECT count(*)>50 FROM snapshot)
      ELSE (SELECT count(*)>50 FROM changes) END AS more,
 coalesce((SELECT max(published) FROM (SELECT published FROM changes ORDER BY published LIMIT 50) e),seq) AS pos
 FROM cursor_state
)
SELECT jsonb_build_object('reset', reset,'more',more,'ids',ids,
 'cursor',pos::text||':'||coalesce((SELECT event_id::text FROM mymedia.outbox WHERE published=pos),'')||':'||
   CASE WHEN snapshot AND more THEN ids[50] ELSE '-' END) ::text AS data
FROM batch
