-- Keep the narrow, synchronously maintained card as a projection of raw fields.
-- Domain decisions are applied by the owning libraries at read time.
DROP VIEW mymedia.metadata_quality, mymedia.metadata_checks,
    mymedia.episode_inventory, mymedia.inventory_card,
    mymedia.episode_mapping, mymedia.anime_links,
    mymedia.anime_quarters, mymedia.subject_mapping, mymedia.catalog_card_source;
DROP INDEX mymedia.catalog_subject;
DROP FUNCTION mymedia.catalog_subject(text,text,text);
DROP TRIGGER subtitle_notice ON mymedia.subtitle_job;
DROP FUNCTION mymedia.subtitle_failure_notice();

ALTER TABLE mymedia.catalog_card DROP COLUMN tag, DROP COLUMN identity,
    DROP COLUMN subject, ADD COLUMN path text, ADD COLUMN meta_bangumi_id text;
CREATE VIEW mymedia.catalog_card_source AS
SELECT id,library_id,series,year,season,episode,provider,external_id,
       coalesce(nullif(series,''),path) AS name,
       coalesce(nullif(meta_title,''),nullif(series,''),'') AS title,
       coalesce(meta_group_id,'') AS mapping,thumbnail,root,missing_since,held,
       problem<>'' AS broken,claim IS NOT NULL AS active,refresh_at,path,meta_bangumi_id
FROM mymedia.catalog_item WHERE NOT removed;
UPDATE mymedia.catalog_card k SET path=c.path,meta_bangumi_id=c.meta_bangumi_id
FROM mymedia.catalog_item c WHERE c.id=k.id;
CREATE INDEX card_subject ON mymedia.catalog_card(meta_bangumi_id) WHERE meta_bangumi_id IS NOT NULL;
CREATE INDEX card_reference ON mymedia.catalog_card(provider,external_id);
CREATE VIEW mymedia.anime_quarters AS
SELECT a.*,date_trunc('quarter',a.premiere::timestamp)::date AS quarter_start,
 (SELECT count(*)::int FROM mymedia.anime_broadcast b WHERE b.subject=a.subject) listed
FROM mymedia.anime_catalog a WHERE a.premiere IS NOT NULL;

-- Workers publish the notice chosen from the final state in the same transaction.
DROP TRIGGER metadata_notice ON mymedia.catalog_item;
DROP TRIGGER deep_notice ON mymedia.deep_check;
DROP TRIGGER scan_notice ON mymedia.scan;
DROP FUNCTION mymedia.queue_notice();

-- Index source facts without embedding a provider or path interpretation.
DROP INDEX mymedia.catalog_bangumi, mymedia.catalog_work_identity, mymedia.episode_reverse;
CREATE INDEX catalog_reference ON mymedia.catalog_item(provider,external_id) WHERE NOT removed;
CREATE INDEX catalog_work_lookup ON mymedia.catalog_item(library_id,series,year,id) WHERE NOT removed;
CREATE INDEX episode_target_lookup ON mymedia.episode_target(kind,tmdb_id,season,episode,position);
DROP FUNCTION mymedia.subtitle_identity(uuid);
