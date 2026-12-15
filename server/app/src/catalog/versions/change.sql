WITH requested AS (
 SELECT * FROM jsonb_to_recordset($2::jsonb) x(id uuid,revision bigint)
), selected AS MATERIALIZED (
 SELECT c.id,c.season,c.episode,mymedia.cut_key(c.library_id,c.path,c.manual_cut) old_key
 FROM mymedia.catalog c JOIN requested q USING(id,revision)
 WHERE c.library_id=$1::uuid AND NOT c.removed
 ORDER BY c.id FOR UPDATE OF c
), valid AS (
 SELECT gen_random_uuid() group_id FROM selected
 HAVING count(*)=jsonb_array_length($2::jsonb)
 AND ($3<>'merge' OR count(DISTINCT (season,episode))=1)
), changed AS (
 UPDATE mymedia.catalog c SET manual_cut=CASE WHEN $3='merge' THEN v.group_id ELSE gen_random_uuid() END,
 revision=c.revision+1,changed_at=now(),note='',claim=NULL,claimed_until=NULL
 FROM selected s CROSS JOIN valid v WHERE c.id=s.id
 RETURNING c.id,s.old_key,mymedia.cut_key(c.library_id,c.path,c.manual_cut) new_key
), history AS (
 UPDATE mymedia.play_session s SET watch_key=m.new_key FROM changed m
 WHERE s.item_id=m.id
), progress AS (
 -- Each new cut starts from the newest playback of its source groups.
 INSERT INTO mymedia.resume(watch_key,item_id,session,started,updated,position,watched,speed,audio,subtitle,dismissed)
 SELECT DISTINCT ON (m.new_key) m.new_key,m.id,CASE WHEN r.item_id=m.id THEN r.session END,
 r.started,r.updated,r.position,r.watched,r.speed,r.audio,r.subtitle,r.dismissed
 FROM changed m JOIN mymedia.resume r ON r.watch_key=m.old_key
 ORDER BY m.new_key,r.started DESC,r.updated DESC,(r.item_id=m.id) DESC,m.id
)
SELECT jsonb_agg(jsonb_build_object('id',id,'key',old_key))::text data FROM changed HAVING count(*)>0
