ALTER TABLE new_subject ADD PRIMARY KEY(bangumi);
ALTER TABLE new_episode ADD PRIMARY KEY(bangumi_episode);
ALTER TABLE new_episode_target ADD PRIMARY KEY(bangumi_episode,position);
ALTER TABLE new_subject_target ADD PRIMARY KEY(bangumi,position);
ANALYZE new_episode_target; ANALYZE new_subject_target;
ANALYZE new_subject; ANALYZE new_episode;

INSERT INTO mymedia.anime_subject AS old SELECT bangumi FROM new_subject
ON CONFLICT(bangumi) DO NOTHING;
INSERT INTO mymedia.subject_target AS old(bangumi,position,kind,tmdb_id,season,episode)
SELECT bangumi,position,kind,tmdb_id,season,episode FROM new_subject_target
ON CONFLICT(bangumi,position) DO UPDATE SET kind=excluded.kind,tmdb_id=excluded.tmdb_id,
 season=excluded.season,episode=excluded.episode
WHERE old.kind IS DISTINCT FROM excluded.kind OR old.tmdb_id IS DISTINCT FROM excluded.tmdb_id
 OR old.season IS DISTINCT FROM excluded.season OR old.episode IS DISTINCT FROM excluded.episode
;
DELETE FROM mymedia.subject_target a WHERE NOT EXISTS(
 SELECT FROM new_subject_target b WHERE a.bangumi=b.bangumi AND a.position=b.position);

-- Capture changed keys as the snapshot is applied. Unchanged rows need neither
-- a conflict update nor another per-item comparison of old and new targets.
CREATE TEMP TABLE changed_episode (bangumi_episode integer NOT NULL) ON COMMIT DROP;
WITH changed AS (
    INSERT INTO mymedia.anime_episode(bangumi_episode,bangumi)
    SELECT n.bangumi_episode,n.bangumi FROM new_episode n
    LEFT JOIN mymedia.anime_episode a USING(bangumi_episode)
    WHERE a.bangumi IS DISTINCT FROM n.bangumi
    ON CONFLICT(bangumi_episode) DO UPDATE SET bangumi=excluded.bangumi
    RETURNING bangumi_episode
)
INSERT INTO changed_episode SELECT bangumi_episode FROM changed;
WITH changed AS (
    INSERT INTO mymedia.episode_target(bangumi_episode,position,kind,tmdb_id,season,episode)
    SELECT n.bangumi_episode,n.position,n.kind,n.tmdb_id,n.season,n.episode FROM new_episode_target n
    LEFT JOIN mymedia.episode_target a USING(bangumi_episode,position)
    WHERE a.bangumi_episode IS NULL OR a.kind IS DISTINCT FROM n.kind OR a.tmdb_id IS DISTINCT FROM n.tmdb_id
       OR a.season IS DISTINCT FROM n.season OR a.episode IS DISTINCT FROM n.episode
    ON CONFLICT(bangumi_episode,position) DO UPDATE SET kind=excluded.kind,tmdb_id=excluded.tmdb_id,
        season=excluded.season,episode=excluded.episode
    RETURNING bangumi_episode
)
INSERT INTO changed_episode SELECT bangumi_episode FROM changed;
WITH removed AS (
    DELETE FROM mymedia.episode_target a WHERE NOT EXISTS(
        SELECT FROM new_episode_target b WHERE a.bangumi_episode=b.bangumi_episode AND a.position=b.position)
    RETURNING bangumi_episode
)
INSERT INTO changed_episode SELECT bangumi_episode FROM removed;
WITH removed AS (
    DELETE FROM mymedia.anime_episode a WHERE NOT EXISTS(
        SELECT FROM new_episode b WHERE b.bangumi_episode=a.bangumi_episode)
    RETURNING bangumi_episode
)
INSERT INTO changed_episode SELECT bangumi_episode FROM removed;
DELETE FROM mymedia.anime_subject a WHERE NOT EXISTS(SELECT FROM new_subject b WHERE b.bangumi=a.bangumi);

DELETE FROM mymedia.subject_target_property;
DELETE FROM mymedia.episode_target_property;
INSERT INTO mymedia.subject_target_property SELECT * FROM new_subject_property;
INSERT INTO mymedia.episode_target_property SELECT * FROM new_episode_property;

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
