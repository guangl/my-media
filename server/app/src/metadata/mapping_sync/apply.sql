-- Each validated parent has one target at position 1. Compare the complete
-- key sets once and write only disjoint additions, updates and removals.
INSERT INTO mymedia.anime_subject(bangumi)
SELECT bangumi FROM new_subject
EXCEPT SELECT bangumi FROM mymedia.anime_subject;

CREATE TEMP TABLE changed_episode (bangumi_episode integer NOT NULL) ON COMMIT DROP;
WITH delta AS (
    SELECT bangumi_episode,n.bangumi,a.bangumi IS NULL AS added
    FROM mymedia.anime_episode a FULL JOIN new_episode n USING(bangumi_episode)
    WHERE a.bangumi IS DISTINCT FROM n.bangumi
), removed AS (
    DELETE FROM mymedia.anime_episode a USING delta d
    WHERE d.bangumi IS NULL AND a.bangumi_episode=d.bangumi_episode
), updated AS (
    UPDATE mymedia.anime_episode a SET bangumi=d.bangumi FROM delta d
    WHERE NOT d.added AND d.bangumi IS NOT NULL AND a.bangumi_episode=d.bangumi_episode
), added AS (
    INSERT INTO mymedia.anime_episode(bangumi_episode,bangumi)
    SELECT bangumi_episode,bangumi FROM delta WHERE added
)
INSERT INTO changed_episode SELECT bangumi_episode FROM delta;

WITH delta AS (
    SELECT bangumi,position,a.position IS NULL AS added,n.position IS NULL AS removed,
           n.kind,n.tmdb_id,n.season,n.episode
    FROM mymedia.subject_target a FULL JOIN new_subject_target n USING(bangumi,position)
    WHERE a.position IS NULL OR n.position IS NULL OR a.kind IS DISTINCT FROM n.kind
       OR a.tmdb_id IS DISTINCT FROM n.tmdb_id OR a.season IS DISTINCT FROM n.season
       OR a.episode IS DISTINCT FROM n.episode
), removed AS (
    DELETE FROM mymedia.subject_target a USING delta d
    WHERE d.removed AND a.bangumi=d.bangumi AND a.position=d.position
), updated AS (
    UPDATE mymedia.subject_target a SET kind=d.kind,tmdb_id=d.tmdb_id,season=d.season,episode=d.episode
    FROM delta d WHERE NOT d.added AND NOT d.removed AND a.bangumi=d.bangumi AND a.position=d.position
)
INSERT INTO mymedia.subject_target(bangumi,position,kind,tmdb_id,season,episode)
SELECT bangumi,position,kind,tmdb_id,season,episode FROM delta WHERE added;

WITH delta AS (
    SELECT bangumi_episode,position,a.position IS NULL AS added,n.position IS NULL AS removed,
           n.kind,n.tmdb_id,n.season,n.episode
    FROM mymedia.episode_target a FULL JOIN new_episode_target n USING(bangumi_episode,position)
    WHERE a.position IS NULL OR n.position IS NULL OR a.kind IS DISTINCT FROM n.kind
       OR a.tmdb_id IS DISTINCT FROM n.tmdb_id OR a.season IS DISTINCT FROM n.season
       OR a.episode IS DISTINCT FROM n.episode
), removed AS (
    DELETE FROM mymedia.episode_target a USING delta d
    WHERE d.removed AND a.bangumi_episode=d.bangumi_episode AND a.position=d.position
), updated AS (
    UPDATE mymedia.episode_target a SET kind=d.kind,tmdb_id=d.tmdb_id,season=d.season,episode=d.episode
    FROM delta d WHERE NOT d.added AND NOT d.removed AND a.bangumi_episode=d.bangumi_episode AND a.position=d.position
), added AS (
    INSERT INTO mymedia.episode_target(bangumi_episode,position,kind,tmdb_id,season,episode)
    SELECT bangumi_episode,position,kind,tmdb_id,season,episode FROM delta WHERE added
)
INSERT INTO changed_episode SELECT bangumi_episode FROM delta;
DELETE FROM mymedia.anime_subject a WHERE NOT EXISTS(SELECT FROM new_subject b WHERE b.bangumi=a.bangumi);

DELETE FROM mymedia.subject_target_property;
DELETE FROM mymedia.episode_target_property;
INSERT INTO mymedia.subject_target_property(bangumi,position,ordinal,path,kind,string_value,number_value,boolean_value)
SELECT bangumi,position,ordinal,path,kind,string_value,number_value::numeric,boolean_value FROM new_subject_property;
INSERT INTO mymedia.episode_target_property(bangumi_episode,position,ordinal,path,kind,string_value,number_value,boolean_value)
SELECT bangumi_episode,position,ordinal,path,kind,string_value,number_value::numeric,boolean_value FROM new_episode_property;

ANALYZE changed_episode;
UPDATE mymedia.catalog_item c SET refresh_at=now(),force_refresh=true
FROM mymedia.anime_identification i
WHERE c.id=i.item_id AND c.fingerprint=i.fingerprint AND NOT c.removed AND NOT c.held
AND c.claim IS NULL AND c.refresh_hold IS NULL AND @{sync_refresh:changed}
AND EXISTS(SELECT FROM changed_episode d WHERE d.bangumi_episode=i.bangumi_episode);

-- The permanent lookup index now covers this snapshot, including inserts and
-- removals in this transaction. Only unlinked local items need a reverse lookup.
WITH unique_links AS (
    SELECT i.item_id,min(t.bangumi_episode) bid FROM mymedia.anime_identification i
    JOIN mymedia.episode_target t ON t.kind=i.verified_kind AND t.tmdb_id=i.verified_tmdb_id
    AND t.season IS NOT DISTINCT FROM i.verified_season AND t.episode IS NOT DISTINCT FROM i.verified_episode
    AND @{target:episode}
    WHERE i.bangumi_episode IS NULL
    GROUP BY i.item_id HAVING @{unique_link}
), linked AS (
    UPDATE mymedia.anime_identification i SET bangumi_episode=u.bid FROM unique_links u
    WHERE i.item_id=u.item_id AND i.bangumi_episode IS NULL RETURNING i.item_id,i.fingerprint
)
UPDATE mymedia.catalog_item c SET refresh_at=now(),force_refresh=true FROM linked
WHERE c.id=linked.item_id AND c.fingerprint=linked.fingerprint AND c.claim IS NULL AND NOT c.held AND NOT c.removed
AND c.refresh_hold IS NULL AND @{sync_refresh:linked};
