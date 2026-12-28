ALTER TABLE new_subject ADD PRIMARY KEY(bangumi);
ALTER TABLE new_episode ADD PRIMARY KEY(bangumi_episode);
ALTER TABLE new_episode_target ADD PRIMARY KEY(bangumi_episode,position);
ALTER TABLE new_subject_target ADD PRIMARY KEY(bangumi,position);
ANALYZE new_episode_target; ANALYZE new_subject_target;
ANALYZE new_subject; ANALYZE new_episode;
UPDATE mymedia.catalog_item c SET refresh_at=now(),force_refresh=true
FROM mymedia.anime_identification i LEFT JOIN mymedia.anime_episode old USING(bangumi_episode)
LEFT JOIN new_episode fresh ON fresh.bangumi_episode=i.bangumi_episode
WHERE c.id=i.item_id AND c.fingerprint=i.fingerprint AND NOT c.removed AND NOT c.held
AND c.claim IS NULL AND c.refresh_hold IS NULL AND @{sync_refresh:changed}
AND (old.bangumi IS DISTINCT FROM fresh.bangumi OR EXISTS(
    SELECT position,kind,tmdb_id,season,episode FROM mymedia.episode_target WHERE bangumi_episode=i.bangumi_episode
    EXCEPT SELECT position,kind,tmdb_id,season,episode FROM new_episode_target WHERE bangumi_episode=i.bangumi_episode
) OR EXISTS(
    SELECT position,kind,tmdb_id,season,episode FROM new_episode_target WHERE bangumi_episode=i.bangumi_episode
    EXCEPT SELECT position,kind,tmdb_id,season,episode FROM mymedia.episode_target WHERE bangumi_episode=i.bangumi_episode
));
WITH unique_links AS (
    SELECT item_id,min(n.bangumi_episode) bid FROM mymedia.anime_identification i
    JOIN new_episode_target n ON n.kind=i.verified_kind AND n.tmdb_id=i.verified_tmdb_id
    AND n.season IS NOT DISTINCT FROM i.verified_season AND n.episode IS NOT DISTINCT FROM i.verified_episode
    AND @{new_target}
    GROUP BY item_id HAVING @{unique_link}
), linked AS (
    UPDATE mymedia.anime_identification i SET bangumi_episode=u.bid FROM unique_links u
    WHERE i.item_id=u.item_id AND i.bangumi_episode IS NULL RETURNING i.item_id,i.fingerprint
)
UPDATE mymedia.catalog_item c SET refresh_at=now(),force_refresh=true FROM linked
WHERE c.id=linked.item_id AND c.fingerprint=linked.fingerprint AND c.claim IS NULL AND NOT c.held AND NOT c.removed
AND c.refresh_hold IS NULL AND @{sync_refresh:linked};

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
INSERT INTO mymedia.anime_episode AS old SELECT bangumi_episode,bangumi FROM new_episode
ON CONFLICT(bangumi_episode) DO UPDATE SET bangumi=excluded.bangumi WHERE old.bangumi<>excluded.bangumi;
INSERT INTO mymedia.episode_target AS old(bangumi_episode,position,kind,tmdb_id,season,episode)
SELECT bangumi_episode,position,kind,tmdb_id,season,episode FROM new_episode_target
ON CONFLICT(bangumi_episode,position) DO UPDATE SET kind=excluded.kind,tmdb_id=excluded.tmdb_id,
 season=excluded.season,episode=excluded.episode
WHERE old.kind IS DISTINCT FROM excluded.kind OR old.tmdb_id IS DISTINCT FROM excluded.tmdb_id
 OR old.season IS DISTINCT FROM excluded.season OR old.episode IS DISTINCT FROM excluded.episode
;
DELETE FROM mymedia.episode_target a WHERE NOT EXISTS(
 SELECT FROM new_episode_target b WHERE a.bangumi_episode=b.bangumi_episode AND a.position=b.position);
DELETE FROM mymedia.anime_episode a WHERE NOT EXISTS(SELECT FROM new_episode b WHERE b.bangumi_episode=a.bangumi_episode);
DELETE FROM mymedia.anime_subject a WHERE NOT EXISTS(SELECT FROM new_subject b WHERE b.bangumi=a.bangumi);

DELETE FROM mymedia.subject_target_property;
DELETE FROM mymedia.episode_target_property;
INSERT INTO mymedia.subject_target_property SELECT * FROM new_subject_property;
INSERT INTO mymedia.episode_target_property SELECT * FROM new_episode_property;
