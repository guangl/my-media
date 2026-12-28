-- Upgrade steps for installed versions only. New databases use 0038_initial.sql.

-- upgrade to 33
-- v33. The caller owns the transaction. Keep the v32 schema and earlier
-- upgrades reproducible; convert both installation paths here.
SET LOCAL statement_timeout = '15min';

-- A preceding catalog backfill can leave deferred child references pending.
-- Validate them before rewriting tables, then restore the insert semantics.
SET CONSTRAINTS ALL IMMEDIATE;
SET CONSTRAINTS ALL DEFERRED;

-- Only unknown provider keys, historical type mismatches and explicit nulls
-- need a variable shape. Preserve each scalar in its own native type. Paths
-- are relative to the owning record. Container markers distinguish [] and {}
-- and distinguish array indexes from object keys that happen to be numbers.
CREATE TYPE mymedia.extension_kind AS ENUM ('object','array','null','string','number','boolean');
CREATE TYPE mymedia.extension_field AS (
    path text[],
    kind mymedia.extension_kind,
    string_value text,
    number_value numeric,
    boolean_value boolean
);

CREATE FUNCTION mymedia.extensions(doc jsonb, known jsonb DEFAULT '{}')
RETURNS mymedia.extension_field[] LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE AS $$
BEGIN
    IF doc=known THEN RETURN '{}'; END IF;
    RETURN ARRAY(
        WITH RECURSIVE walk(path, v, projected, pos) AS (
            SELECT ARRAY[]::text[],doc,known,0::bigint
            UNION ALL
            SELECT path||child.k,child.val,child.expected,child.n
            FROM walk w CROSS JOIN LATERAL (
                SELECT key,value,w.projected->key,0::bigint
                FROM jsonb_each(CASE WHEN jsonb_typeof(v)='object' THEN v ELSE '{}' END)
                UNION ALL
                SELECT (n-1)::text,value,w.projected->(n-1)::int,n
                FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v)='array' THEN v ELSE '[]' END)
                    WITH ORDINALITY a(value,n)
            ) child(k,val,expected,n)
            WHERE child.val IS DISTINCT FROM child.expected
        )
        SELECT ROW(path,jsonb_typeof(v)::mymedia.extension_kind,
                   CASE WHEN jsonb_typeof(v)='string' THEN v#>>'{}' END,
                   CASE WHEN jsonb_typeof(v)='number' THEN v::numeric END,
                   CASE WHEN jsonb_typeof(v)='boolean' THEN v::boolean END)::mymedia.extension_field
        FROM walk
        WHERE projected IS NULL OR jsonb_typeof(v) NOT IN ('object','array')
           OR jsonb_typeof(v)<>jsonb_typeof(projected)
        ORDER BY cardinality(path),path[1:cardinality(path)-1],pos,path
    );
END $$;

CREATE FUNCTION mymedia.restore(fields mymedia.extension_field[], base jsonb DEFAULT '{}')
RETURNS jsonb LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE AS $$
DECLARE
    f mymedia.extension_field;
    value jsonb;
BEGIN
    -- Avoid copying a whole provider response once per leaf. Split large
    -- branches by their first key and merge the siblings in a single pass.
    IF cardinality(fields)>48 THEN
        IF cardinality(fields[1].path)=0 THEN
            base:=CASE fields[1].kind WHEN 'array' THEN '[]'::jsonb ELSE '{}'::jsonb END;
            fields:=fields[2:];
        END IF;
        WITH branches AS (
            SELECT path[1] k,array_agg(ROW(path[2:],kind,string_value,number_value,boolean_value)
                ::mymedia.extension_field ORDER BY n) children
            FROM unnest(fields) WITH ORDINALITY t(path,kind,string_value,number_value,boolean_value,n)
            GROUP BY path[1]
        ), siblings AS (
            SELECT k,mymedia.restore(children,coalesce(CASE jsonb_typeof(base)
                WHEN 'array' THEN base->k::int ELSE base->k END,'{}')) v
            FROM branches
            UNION ALL
            SELECT (n-1)::text,element
            FROM jsonb_array_elements(CASE WHEN jsonb_typeof(base)='array' THEN base ELSE '[]' END)
                WITH ORDINALITY a(element,n)
            WHERE NOT EXISTS (SELECT FROM branches WHERE k=(n-1)::text)
        )
        SELECT CASE WHEN jsonb_typeof(base)='array' THEN jsonb_agg(v ORDER BY
                    CASE WHEN jsonb_typeof(base)='array' THEN k::int END)
            ELSE base||jsonb_object_agg(k,v) END INTO value FROM siblings;
        RETURN value;
    END IF;
    FOREACH f IN ARRAY fields LOOP
        value := CASE f.kind
            WHEN 'string' THEN to_jsonb(f.string_value)
            WHEN 'number' THEN to_jsonb(f.number_value)
            WHEN 'boolean' THEN to_jsonb(f.boolean_value)
            WHEN 'object' THEN '{}'::jsonb
            WHEN 'array' THEN '[]'::jsonb
            WHEN 'null' THEN 'null'::jsonb END;
        IF cardinality(f.path)=0 THEN base:=value;
        ELSE base:=jsonb_set(base,f.path,value); END IF;
    END LOOP;
    RETURN base;
END $$;

-- Assignment only. The existing catalog write triggers split inbound fields
-- into columns and child rows before insertion. Never implicitly convert
-- persisted records back to documents in filters, joins or comparisons.
CREATE FUNCTION mymedia.incoming(doc jsonb) RETURNS mymedia.extension_field[]
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT mymedia.extensions(doc)
$$;
CREATE CAST (jsonb AS mymedia.extension_field[]) WITH FUNCTION mymedia.incoming(jsonb) AS ASSIGNMENT;

-- Populate a named snapshot, retaining only values not represented by its
-- declared attributes. The private attribute is never taken from the client.
CREATE FUNCTION mymedia.snapshot(base anyelement, doc jsonb) RETURNS anyelement
LANGUAGE plpgsql IMMUTABLE PARALLEL SAFE AS $$
DECLARE
    data jsonb;
    pair record;
    typed record;
    projected jsonb;
    extras mymedia.extension_field[];
    mismatch text[];
    changed boolean:=false;
BEGIN
    IF doc IS NULL THEN RETURN NULL; END IF;
    data:=CASE WHEN jsonb_typeof(doc)='object' THEN doc-'_extensions' ELSE '{}'::jsonb END;
    BEGIN
        base:=jsonb_populate_record(base,data);
    EXCEPTION WHEN data_exception THEN
        -- An old client may have used an incompatible shape for one key.
        base:=jsonb_populate_record(base,'{}');
        FOR pair IN SELECT * FROM jsonb_each(data) LOOP
            BEGIN
                base:=jsonb_populate_record(base,jsonb_build_object(pair.key,pair.value));
            EXCEPTION WHEN data_exception THEN NULL;
            END;
        END LOOP;
    END;
    projected:=jsonb_strip_nulls(to_jsonb(base)-'_extensions');
    extras:=mymedia.extensions(doc,projected);
    -- PostgreSQL can coerce an object into text, or a numeric string into
    -- a number. Keep incompatible values only in their original type.
    IF cardinality(extras)>0 AND projected<>'{}' THEN
        FOR mismatch IN SELECT path FROM unnest(extras)
            WHERE cardinality(path)>0 AND projected#>path IS NOT NULL
        LOOP
            projected:=jsonb_set(projected,mismatch,'null',false);
            changed:=true;
        END LOOP;
        IF changed THEN base:=jsonb_populate_record(base,projected); END IF;
    END IF;
    typed:=base;
    typed._extensions:=extras;
    RETURN typed;
END $$;

CREATE FUNCTION mymedia.wire(value anyelement) RETURNS jsonb
LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE AS $$
BEGIN
    RETURN mymedia.restore(value._extensions,jsonb_strip_nulls(to_jsonb(value)-'_extensions'));
END $$;

CREATE FUNCTION mymedia.wire_list(entries anyarray) RETURNS jsonb
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT coalesce(jsonb_agg(mymedia.wire(entries[i]) ORDER BY i),'[]')
    FROM generate_subscripts(entries,1) i
$$;

CREATE TYPE mymedia.theme AS (
    theme text, columns integer, appearance text, tint numeric[], "posterTint" boolean, wallpaper text,
    blur numeric, font text, size integer, radius integer, spacing integer,
    "posterWidth" integer, layout text, sidebar text[], hidden text[], motion boolean,
    _extensions mymedia.extension_field[]
);
ALTER TABLE mymedia.appearance ALTER settings TYPE mymedia.theme
    USING mymedia.snapshot(NULL::mymedia.theme,settings);

-- Fingerprints are unsigned 64-bit values, including values above bigint.
CREATE TYPE mymedia.sample_region AS (
    video numeric(20,0)[], audio numeric(20,0)[], _extensions mymedia.extension_field[]
);
CREATE FUNCTION mymedia.regions(doc jsonb) RETURNS mymedia.sample_region[]
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT ARRAY(SELECT mymedia.snapshot(NULL::mymedia.sample_region,v) FROM jsonb_array_elements(doc) v)
$$;
ALTER TABLE mymedia.media_sample ALTER signature TYPE mymedia.sample_region[]
    USING mymedia.regions(signature);

-- The short-lived provider response cache previously stored a serialized
-- document in text. Its keys belong to the external protocol.
ALTER TABLE mymedia.metadata_response ALTER payload TYPE mymedia.extension_field[]
    USING mymedia.extensions(payload::jsonb);

CREATE TYPE mymedia.subtitle_rejection AS (
    source text, reason text, extra mymedia.extension_field[]
);
CREATE FUNCTION mymedia.rejections(doc jsonb) RETURNS mymedia.subtitle_rejection[]
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT ARRAY(SELECT ROW(key,
        CASE WHEN jsonb_typeof(value)='string' THEN value#>>'{}' END,
        CASE WHEN jsonb_typeof(value)<>'string' THEN mymedia.extensions(value) END
    )::mymedia.subtitle_rejection FROM jsonb_each(doc) ORDER BY key)
$$;
CREATE FUNCTION mymedia.rejection_map(entries mymedia.subtitle_rejection[]) RETURNS jsonb
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT coalesce(jsonb_object_agg(source,coalesce(to_jsonb(reason),mymedia.restore(extra))),'{}') FROM unnest(entries)
$$;
ALTER TABLE mymedia.subtitle_job DROP CONSTRAINT subtitle_job_reserved_rejections_check,
    ALTER reserved_rejections TYPE mymedia.subtitle_rejection[]
    USING mymedia.rejections(reserved_rejections);

-- Harvest requests, immutable candidate lists and source results. A target
-- refers to a historical revision, even after the current item is removed.
CREATE TYPE mymedia.harvest_target AS (id uuid, revision text);
CREATE TYPE mymedia.export_options AS (
    metadata boolean, raw boolean, nfo boolean, poster boolean, backdrop boolean,
    stills boolean, portraits text[], synopsis boolean, ratings boolean, credits boolean,
    episodes boolean, prefix text, directory text
);
CREATE TYPE mymedia.harvest_request AS (
    kind text, query text, year integer, provider text, external text, languages text[],
    targets mymedia.harvest_target[], source_files text[], ai boolean, export mymedia.export_options,
    confirmed boolean, _extensions mymedia.extension_field[]
);
CREATE TYPE mymedia.harvest_candidate AS (
    provider text, id text, title text, original_title text, match_titles text[],
    year integer, original_languages text[], cover_url text, _extensions mymedia.extension_field[]
);
CREATE TYPE mymedia.harvest_rating AS (value numeric, scale numeric, count numeric(20,0));
CREATE TYPE mymedia.harvest_episode AS (
    id bigint, url text, date text, number numeric, season integer, title text, title_cn text,
    title_original text, description text, runtime_minutes integer
);
CREATE TYPE mymedia.harvest_fields AS (
    title text, original_title text, original_languages text[], cover_url text, backdrop_url text,
    imdb_id text, tmdb_id text, bangumi_id text, tvmaze_id text, dvd_id text, content_id text,
    title_original text, title_en text, description text, description_original text,
    overview text, synopsis text, release_date text, end_date text, year integer,
    rating mymedia.harvest_rating, imdb_rating mymedia.harvest_rating,
    episodes mymedia.harvest_episode[], episode_count integer, runtime_minutes integer,
    actors text[], actresses text[], voice_actors text[], other_cast text[],
    genres text[], countries text[], languages text[], tags text[], directors text[], studios text[]
);
CREATE TYPE mymedia.harvest_source AS (
    provider text, url text, status text, note text, fields mymedia.harvest_fields
);
CREATE TYPE mymedia.harvest_identity AS (provider text, id text);
CREATE TYPE mymedia.harvest_result AS (
    schema_version integer, media_type text, query text, work_id text, fields mymedia.harvest_fields,
    metadata_languages text[], sources mymedia.harvest_source[], identity mymedia.harvest_identity, source_files text[],
    _extensions mymedia.extension_field[]
);
CREATE FUNCTION mymedia.target_ids(targets mymedia.harvest_target[]) RETURNS uuid[]
LANGUAGE sql IMMUTABLE AS $$
    SELECT ARRAY(SELECT id FROM unnest(targets))
$$;
CREATE FUNCTION mymedia.candidates(doc jsonb) RETURNS mymedia.harvest_candidate[]
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT ARRAY(SELECT mymedia.snapshot(NULL::mymedia.harvest_candidate,v) FROM jsonb_array_elements(doc) v)
$$;
ALTER TABLE mymedia.harvest
    DROP search_query, DROP media_kind, DROP release_year, DROP confirmed, DROP source_files,
    DROP target_ids, DROP result_title, DROP work_id, DROP original_languages;
ALTER TABLE mymedia.harvest
    ALTER request TYPE mymedia.harvest_request USING mymedia.snapshot(NULL::mymedia.harvest_request,request),
    ALTER candidates DROP DEFAULT,
    ALTER candidates TYPE mymedia.harvest_candidate[] USING mymedia.candidates(candidates),
    ALTER record TYPE mymedia.harvest_result USING mymedia.snapshot(NULL::mymedia.harvest_result,record);
ALTER TABLE mymedia.harvest
    ALTER candidates SET DEFAULT '{}',
    ADD search_query text GENERATED ALWAYS AS ((request).query) STORED,
    ADD media_kind text GENERATED ALWAYS AS ((request).kind) STORED,
    ADD release_year integer GENERATED ALWAYS AS ((request).year) STORED,
    ADD confirmed boolean GENERATED ALWAYS AS ((request).confirmed) STORED,
    ADD source_files text[] GENERATED ALWAYS AS ((request).source_files) STORED,
    ADD target_ids uuid[] GENERATED ALWAYS AS (mymedia.target_ids((request).targets)) STORED,
    ADD result_title text GENERATED ALWAYS AS ((record).fields.title) STORED,
    ADD work_id text GENERATED ALWAYS AS ((record).work_id) STORED,
    ADD original_languages text[] GENERATED ALWAYS AS ((record).fields.original_languages) STORED;
CREATE INDEX harvest_match ON mymedia.harvest(library,search_query,media_kind,created DESC)
    WHERE status='done' AND confirmed;

-- File plans keep the selected revision, confirmation and journal separate.
-- Paths need to outlive their corresponding catalog entries for undo.
CREATE TYPE mymedia.file_selection AS (id uuid, revision bigint);
CREATE TYPE mymedia.file_intent AS (
    action text, scope text, items mymedia.file_selection[], track numeric(20,0),
    "deleteSubscriptions" boolean, root integer, _extensions mymedia.extension_field[]
);
CREATE TYPE mymedia.subscription_identity AS (
    kind text, title text, ref text, bgm text, year text, season numeric(20,0)
);
CREATE TYPE mymedia.plan_subscription AS (key text, label text, identity mymedia.subscription_identity);
CREATE TYPE mymedia.plan_header AS (
    action text, roots text[], subscriptions mymedia.plan_subscription[], _extensions mymedia.extension_field[]
);
CREATE TYPE mymedia.extraction_track AS (video text, stamp text, stream text, format text, convert_text boolean);
CREATE TYPE mymedia.destination AS (path text, device numeric(20,0), inode numeric(20,0));
CREATE TYPE mymedia.file_details AS (
    track mymedia.extraction_track, item uuid, stamp text, bytes numeric(20,0),
    allocated numeric(20,0), links numeric(20,0), destination_dir mymedia.destination,
    _extensions mymedia.extension_field[]
);
CREATE FUNCTION mymedia.file_details(doc jsonb) RETURNS mymedia.file_details
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT mymedia.snapshot(NULL::mymedia.file_details,
        CASE WHEN jsonb_typeof(d)='array' AND jsonb_array_length(d)=3
             THEN jsonb_set(doc,'{destination_dir}',jsonb_build_object('path',d->0,'device',d->1,'inode',d->2))
             ELSE doc END)
    FROM (SELECT doc->'destination_dir' d) dest
$$;
CREATE FUNCTION mymedia.file_json(path text, target text, target_present boolean, details mymedia.file_details) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object('path',path) || mymedia.wire(details)
        || CASE WHEN target_present THEN jsonb_build_object('target',target) ELSE '{}'::jsonb END
        || CASE WHEN (details).destination_dir IS DISTINCT FROM NULL THEN
            jsonb_build_object('destination_dir',jsonb_build_array(
                (details).destination_dir.path,(details).destination_dir.device,(details).destination_dir.inode))
           ELSE '{}'::jsonb END
$$;

DROP TRIGGER index_plan_paths ON mymedia.file_plan;
DROP FUNCTION mymedia.index_plan_paths();
ALTER TABLE mymedia.plan_path ADD details mymedia.file_details, ADD target_present boolean;
UPDATE mymedia.plan_path f SET
    target_present=(p.manifest->'files'->(f.position-1)) ? 'target',
    details=mymedia.file_details((p.manifest->'files'->(f.position-1))-'path'-'target')
    FROM mymedia.file_plan p WHERE p.id=f.plan_id;
ALTER TABLE mymedia.plan_path ALTER details SET NOT NULL, ALTER target_present SET NOT NULL;
CREATE TABLE mymedia.plan_receipt (
    plan_id uuid NOT NULL REFERENCES mymedia.file_plan(id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position>0),
    path text NOT NULL,
    target text,
    target_present boolean NOT NULL,
    details mymedia.file_details NOT NULL,
    PRIMARY KEY (plan_id,position)
);
INSERT INTO mymedia.plan_receipt
    SELECT id,n,v->>'path',v->>'target',v ? 'target',mymedia.file_details(v-'path'-'target')
    FROM mymedia.file_plan, jsonb_array_elements(completed) WITH ORDINALITY t(v,n);

ALTER TABLE mymedia.file_plan
    ALTER file_count DROP EXPRESSION, ALTER completed_count DROP EXPRESSION,
    DROP action, DROP plan_roots, DROP plan_scope, DROP target_root;
ALTER TABLE mymedia.file_plan
    DROP completed,
    ALTER intent TYPE mymedia.file_intent USING mymedia.snapshot(NULL::mymedia.file_intent,intent),
    ALTER manifest TYPE mymedia.plan_header USING mymedia.snapshot(NULL::mymedia.plan_header,manifest-'files');
ALTER TABLE mymedia.file_plan
    ALTER completed_count SET DEFAULT 0,
    ADD action text GENERATED ALWAYS AS ((manifest).action) STORED,
    ADD plan_roots text[] GENERATED ALWAYS AS ((manifest).roots) STORED,
    ADD plan_scope text GENERATED ALWAYS AS ((intent).scope) STORED,
    ADD target_root integer GENERATED ALWAYS AS ((intent).root) STORED;

CREATE FUNCTION mymedia.plan_files(plan uuid, receipts boolean) RETURNS jsonb
LANGUAGE sql STABLE AS $$
    SELECT coalesce(jsonb_agg(mymedia.file_json(path,target,target_present,details) ORDER BY position),'[]')
    FROM (
        SELECT position,path,target,target_present,details FROM mymedia.plan_path WHERE NOT receipts AND plan_id=plan
        UNION ALL
        SELECT position,path,target,target_present,details FROM mymedia.plan_receipt WHERE receipts AND plan_id=plan
    ) files
$$;

-- Rebuild only the views and triggers that depend on changed column types.
DROP VIEW mymedia.episode_inventory, mymedia.inventory_card, mymedia.metadata_quality,
    mymedia.metadata_checks, mymedia.review_file, mymedia.catalog_card_source,
    mymedia.anime_quarters, mymedia.episode_mapping, mymedia.subject_mapping;
DROP FUNCTION mymedia.subtitle_identity(mymedia.library,mymedia.catalog);
DROP VIEW mymedia.catalog;
DROP TRIGGER metadata_time ON mymedia.catalog_item;
DROP TRIGGER sync_catalog_card ON mymedia.catalog_item;
DROP TRIGGER unpack_metadata ON mymedia.catalog_item;
DROP TRIGGER unpack_probe ON mymedia.catalog_item;

CREATE TYPE mymedia.subtitle_receipt AS (tag text, digest text, "timingSource" text);
CREATE TYPE mymedia.detected_mark AS (start numeric, "end" numeric, source text, locked boolean);
CREATE TYPE mymedia.detected_segments AS (
    op mymedia.detected_mark, ed mymedia.detected_mark, recap mymedia.detected_mark, preview mymedia.detected_mark
);
CREATE TYPE mymedia.probe_supplement AS (
    "generatedSubtitle" mymedia.subtitle_receipt, segments mymedia.detected_segments,
    _extensions mymedia.extension_field[]
);
CREATE FUNCTION mymedia.probe_supplement(doc jsonb) RETURNS mymedia.probe_supplement
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT mymedia.snapshot(NULL::mymedia.probe_supplement,doc)
$$;
CREATE CAST (jsonb AS mymedia.probe_supplement) WITH FUNCTION mymedia.probe_supplement(jsonb) AS ASSIGNMENT;

ALTER TABLE mymedia.catalog_item DROP generated_subtitle_digest;
ALTER TABLE mymedia.catalog_item
    ALTER metadata_extra DROP DEFAULT,
    ALTER metadata_extra TYPE mymedia.extension_field[] USING mymedia.extensions(metadata_extra),
    ALTER probe_extra TYPE mymedia.probe_supplement USING mymedia.probe_supplement(probe_extra);
ALTER TABLE mymedia.catalog_item
    ALTER metadata_extra SET DEFAULT '{}',
    ADD generated_subtitle_digest text GENERATED ALWAYS AS ((probe_extra)."generatedSubtitle".digest) STORED;

ALTER TABLE mymedia.library ALTER rule_extensions DROP DEFAULT,
    ALTER rule_extensions TYPE mymedia.extension_field[] USING mymedia.extensions(rule_extensions);
ALTER TABLE mymedia.library ALTER rule_extensions SET DEFAULT '{}';
ALTER TABLE mymedia.catalog_track ALTER extra TYPE mymedia.extension_field[] USING mymedia.extensions(extra);
ALTER TABLE mymedia.catalog_content ALTER extra TYPE mymedia.extension_field[] USING mymedia.extensions(extra);
ALTER TABLE mymedia.catalog_credit ALTER extra TYPE mymedia.extension_field[] USING mymedia.extensions(extra);
ALTER TABLE mymedia.anime_broadcast ALTER extra DROP DEFAULT,
    ALTER extra TYPE mymedia.extension_field[] USING mymedia.extensions(extra);
ALTER TABLE mymedia.anime_broadcast ALTER extra SET DEFAULT '{}';
ALTER TABLE mymedia.anime_relation ALTER extra DROP DEFAULT,
    ALTER extra TYPE mymedia.extension_field[] USING mymedia.extensions(extra);
ALTER TABLE mymedia.anime_relation ALTER extra SET DEFAULT '{}';
ALTER TABLE mymedia.collection_part ALTER extra DROP DEFAULT,
    ALTER extra TYPE mymedia.extension_field[] USING mymedia.extensions(extra);
ALTER TABLE mymedia.collection_part ALTER extra SET DEFAULT '{}';
ALTER TABLE mymedia.guide_episode ALTER extra DROP DEFAULT,
    ALTER extra TYPE mymedia.extension_field[] USING mymedia.extensions(extra);
ALTER TABLE mymedia.guide_episode ALTER extra SET DEFAULT '{}';

DROP FUNCTION mymedia.target(jsonb), mymedia.target_json(mymedia.tmdb_target);
ALTER TYPE mymedia.tmdb_target RENAME TO legacy_target;
CREATE TYPE mymedia.tmdb_target AS (
    kind text, tmdb_id integer, season integer, episode integer, extra mymedia.extension_field[]
);
CREATE FUNCTION mymedia.convert_target(t mymedia.legacy_target) RETURNS mymedia.tmdb_target
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT t.kind,t.tmdb_id,t.season,t.episode,mymedia.extensions(t.extra)
$$;
ALTER TABLE mymedia.anime_identification ALTER verified TYPE mymedia.tmdb_target USING mymedia.convert_target(verified);
ALTER TABLE mymedia.episode_target ALTER target TYPE mymedia.tmdb_target USING mymedia.convert_target(target);
ALTER TABLE mymedia.subject_target ALTER target TYPE mymedia.tmdb_target USING mymedia.convert_target(target);
DROP FUNCTION mymedia.convert_target(mymedia.legacy_target);
DROP TYPE mymedia.legacy_target;

CREATE OR REPLACE FUNCTION mymedia.capture_event() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
 CASE TG_TABLE_NAME
 WHEN 'scan' THEN
   IF TG_OP='INSERT' OR NEW.status<>OLD.status THEN
     INSERT INTO mymedia.event_log(category,subject,message,warning)
      VALUES('scan',NEW.id,NEW.status,NEW.status='failed');
   END IF;
 WHEN 'file_plan' THEN
   IF NEW.status<>OLD.status AND NEW.action IS NOT NULL THEN
     INSERT INTO mymedia.event_log(category,subject,message,warning)
      VALUES('files',NEW.id,NEW.action||' '||NEW.status,NEW.status IN ('stopped','interrupted'));
   END IF;
 WHEN 'catalog_log' THEN
   INSERT INTO mymedia.event_log(category,subject,message,warning)
     VALUES('metadata',NEW.item_id,'资料变更',false);
 WHEN 'play_session' THEN
   INSERT INTO mymedia.event_log(category,subject,message,warning)
     VALUES('playback',NEW.id,'创建播放会话',false);
 END CASE;
 RETURN NULL;
END $$;

CREATE FUNCTION mymedia.target(v jsonb) RETURNS mymedia.tmdb_target
    LANGUAGE sql IMMUTABLE STRICT
    AS $$
    SELECT v->>'type',(v->>'id')::int,(v->>'season')::int,(v->>'episode')::int,
           mymedia.extensions(v-ARRAY['type','id','season','episode'])
$$;

CREATE FUNCTION mymedia.target_json(t mymedia.tmdb_target) RETURNS jsonb
    LANGUAGE sql IMMUTABLE STRICT
    AS $$
    SELECT mymedia.restore(t.extra) || jsonb_strip_nulls(jsonb_build_object(
        'type',t.kind,'id',t.tmdb_id,'season',t.season,'episode',t.episode))
$$;

CREATE OR REPLACE FUNCTION mymedia.content_json(r mymedia.catalog_content) RETURNS jsonb
    LANGUAGE sql STABLE
    AS $$
    SELECT jsonb_strip_nulls(jsonb_build_object('title',r.title,'group',r.section,'line',r.line,'startMs',r.start_ms))||mymedia.restore(r.extra)
$$;

CREATE OR REPLACE FUNCTION mymedia.track_json(t mymedia.catalog_track) RETURNS jsonb
    LANGUAGE sql STABLE
    AS $$
    SELECT jsonb_strip_nulls(to_jsonb(t)-ARRAY['item_id','position','extra'])||mymedia.restore(t.extra)
$$;

CREATE OR REPLACE FUNCTION mymedia.metadata_json(c mymedia.catalog_item) RETURNS jsonb
    LANGUAGE sql STABLE
    AS $$
    SELECT mymedia.restore(c.metadata_extra) || jsonb_strip_nulls(
    jsonb_build_object(
        'title',c.meta_title, 'original',c.meta_original, 'summary',c.meta_summary,
        'date',c.meta_date, 'filmingDate',c.meta_filming_date, 'episodeTitle',c.meta_episode_title,
        'episodeSummary',c.meta_episode_summary, 'seasonTitle',c.meta_season_title, 'still',c.meta_still,
        'poster',c.meta_poster, 'seasonPoster',c.meta_season_poster, 'backdrop',c.meta_backdrop,
        'landscape',c.meta_landscape, 'logo',c.meta_logo, 'gallery',c.meta_gallery,
        'genres',c.meta_genres, 'characters',c.meta_characters, 'country',c.meta_country,
        'language',c.meta_language, 'status',c.meta_status, 'movieSeries',c.meta_movie_series,
        'mediaType',c.meta_media_type, 'groupId',c.meta_group_id, 'bangumiId',c.meta_bangumi_id,
        '_tmdbHint',c.meta_tmdb_hint, '_setMovie',c.meta_set_movie, '_setId',c.meta_set_id,
        '_episodeFallback',c.meta_episode_fallback, '_releaseName',c.meta_release_name, '_sourceAliases',c.meta_source_aliases,
        'aliases',c.meta_aliases, 'rating',c.meta_rating, 'votes',c.meta_votes,
        '_summarySource',c.meta_summary_source, '_episodeSummarySource',c.meta_episode_summary_source, 'cast',c.meta_cast,
        'voice_actors',c.meta_voice_actors, 'actresses',c.meta_actresses, 'actors',c.meta_actors,
        'other_cast',c.meta_other_cast) ||
    jsonb_build_object(
        'tags',c.meta_tags,
        'companies',c.meta_companies,
        'distributors',c.meta_distributors,
        'voices',c.meta_voices,
        'directors',c.meta_directors,
        'classification',c.meta_classification,
        'runtime',c.meta_runtime,
        'duration',c.meta_duration,
        'resolution',c.meta_resolution,
        'episodeCount',c.meta_episode_count,
        'seasonCount',c.meta_season_count,
        'director',c.meta_director, 'writer',c.meta_writer, 'studio',c.meta_studio,
        'tagline',c.meta_tagline, '_automatic',c.meta_automatic, '_verifiedTitle',c.meta_verified_title,
        '_verifiedOriginal',c.meta_verified_original, '_inferredChapter',c.meta_inferred_chapter, 'episodeAirDate',c.episode_air_date))
    || coalesce((SELECT jsonb_build_object('_credits',jsonb_agg(jsonb_strip_nulls(jsonb_build_object(
        'id',person_id,'name',name,'role',role,'character',character_name))||mymedia.restore(extra) ORDER BY position))
        FROM mymedia.catalog_credit WHERE item_id=c.id HAVING count(*)>0),'{}')
    || coalesce((SELECT jsonb_object_agg(provider,external_id) FROM mymedia.catalog_identifier WHERE item_id=c.id),'{}')
    || coalesce((SELECT jsonb_object_agg(k,v) FROM mymedia.catalog_rating r,
        LATERAL (VALUES(provider||'Score',score),(provider||'Votes',votes)) a(k,v)
        WHERE r.item_id=c.id AND v IS NOT NULL),'{}')
    || coalesce((SELECT jsonb_object_agg(k,coalesce(mymedia.restore(c.metadata_extra)->k,'{}')||entries) FROM (
        SELECT k,jsonb_object_agg(field,v) entries FROM mymedia.catalog_translation t,
        LATERAL (VALUES('_machineSource',source_text),('_machine',translated),('_machineTarget',target_language)) a(k,v)
        WHERE t.item_id=c.id AND v IS NOT NULL GROUP BY k) maps),'{}')
$$;

CREATE OR REPLACE FUNCTION mymedia.metadata_time() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF mymedia.restore(NEW.metadata_extra) IS DISTINCT FROM mymedia.metadata_json(OLD) THEN NEW.changed_at:=now(); END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION mymedia.probe_json(c mymedia.catalog_item) RETURNS jsonb
    LANGUAGE sql STABLE
    AS $$
    SELECT jsonb_strip_nulls(to_jsonb(c.probe)) || mymedia.wire(c.probe_extra) ||
        CASE WHEN c.has_tracks THEN jsonb_build_object('tracks',coalesce((
            SELECT jsonb_agg(mymedia.track_json(t) ORDER BY position)
            FROM mymedia.catalog_track t WHERE t.item_id=c.id),'[]')) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION mymedia.unpack_metadata() RETURNS trigger
    LANGUAGE plpgsql
    AS $_$
DECLARE
    f jsonb := mymedia.restore(NEW.metadata_extra);
    k text;
    v jsonb;
    src jsonb;
    dst jsonb;
    lang jsonb;
BEGIN
    IF jsonb_typeof(f)<>'object' THEN RAISE EXCEPTION 'Invalid metadata for %', NEW.id; END IF;
    IF TG_OP='INSERT' AND f='{}' THEN RETURN NEW; END IF;
    NEW.meta_tags := CASE WHEN jsonb_typeof(f->'tags')='string' THEN f->>'tags' END;
    NEW.meta_companies := CASE WHEN jsonb_typeof(f->'companies')='string' THEN f->>'companies' END;
    NEW.meta_distributors := CASE WHEN jsonb_typeof(f->'distributors')='string' THEN f->>'distributors' END;
    NEW.meta_voices := CASE WHEN jsonb_typeof(f->'voices')='string' THEN f->>'voices' END;
    NEW.meta_directors := CASE WHEN jsonb_typeof(f->'directors')='string' THEN f->>'directors' END;
    NEW.meta_classification := CASE WHEN jsonb_typeof(f->'classification')='string' THEN f->>'classification' END;
    NEW.meta_runtime := CASE WHEN jsonb_typeof(f->'runtime')='string' THEN f->>'runtime' END;
    NEW.meta_duration := CASE WHEN jsonb_typeof(f->'duration')='string' THEN f->>'duration' END;
    NEW.meta_resolution := CASE WHEN jsonb_typeof(f->'resolution')='string' THEN f->>'resolution' END;
    NEW.meta_episode_count := CASE WHEN jsonb_typeof(f->'episodeCount')='string' THEN f->>'episodeCount' END;
    NEW.meta_season_count := CASE WHEN jsonb_typeof(f->'seasonCount')='string' THEN f->>'seasonCount' END;
    NEW.meta_title := CASE WHEN jsonb_typeof(f->'title')='string' THEN (f->>'title') END;
    NEW.meta_original := CASE WHEN jsonb_typeof(f->'original')='string' THEN (f->>'original') END;
    NEW.meta_summary := CASE WHEN jsonb_typeof(f->'summary')='string' THEN (f->>'summary') END;
    NEW.meta_date := CASE WHEN jsonb_typeof(f->'date')='string' THEN (f->>'date') END;
    NEW.meta_filming_date := CASE WHEN jsonb_typeof(f->'filmingDate')='string' THEN (f->>'filmingDate') END;
    NEW.meta_episode_title := CASE WHEN jsonb_typeof(f->'episodeTitle')='string' THEN (f->>'episodeTitle') END;
    NEW.meta_episode_summary := CASE WHEN jsonb_typeof(f->'episodeSummary')='string' THEN (f->>'episodeSummary') END;
    NEW.meta_season_title := CASE WHEN jsonb_typeof(f->'seasonTitle')='string' THEN (f->>'seasonTitle') END;
    NEW.meta_still := CASE WHEN jsonb_typeof(f->'still')='string' THEN (f->>'still') END;
    NEW.meta_poster := CASE WHEN jsonb_typeof(f->'poster')='string' THEN (f->>'poster') END;
    NEW.meta_season_poster := CASE WHEN jsonb_typeof(f->'seasonPoster')='string' THEN (f->>'seasonPoster') END;
    NEW.meta_backdrop := CASE WHEN jsonb_typeof(f->'backdrop')='string' THEN (f->>'backdrop') END;
    NEW.meta_landscape := CASE WHEN jsonb_typeof(f->'landscape')='string' THEN (f->>'landscape') END;
    NEW.meta_logo := CASE WHEN jsonb_typeof(f->'logo')='string' THEN (f->>'logo') END;
    NEW.meta_gallery := CASE WHEN jsonb_typeof(f->'gallery')='string' THEN (f->>'gallery') END;
    NEW.meta_genres := CASE WHEN jsonb_typeof(f->'genres')='string' THEN (f->>'genres') END;
    NEW.meta_characters := CASE WHEN jsonb_typeof(f->'characters')='string' THEN (f->>'characters') END;
    NEW.meta_country := CASE WHEN jsonb_typeof(f->'country')='string' THEN (f->>'country') END;
    NEW.meta_language := CASE WHEN jsonb_typeof(f->'language')='string' THEN (f->>'language') END;
    NEW.meta_status := CASE WHEN jsonb_typeof(f->'status')='string' THEN (f->>'status') END;
    NEW.meta_movie_series := CASE WHEN jsonb_typeof(f->'movieSeries')='string' THEN (f->>'movieSeries') END;
    NEW.meta_media_type := CASE WHEN jsonb_typeof(f->'mediaType')='string' THEN (f->>'mediaType') END;
    NEW.meta_group_id := CASE WHEN jsonb_typeof(f->'groupId')='string' THEN (f->>'groupId') END;
    NEW.meta_bangumi_id := CASE WHEN jsonb_typeof(f->'bangumiId')='string' THEN (f->>'bangumiId') END;
    NEW.meta_tmdb_hint := CASE WHEN jsonb_typeof(f->'_tmdbHint')='string' THEN (f->>'_tmdbHint') END;
    NEW.meta_set_movie := CASE WHEN jsonb_typeof(f->'_setMovie')='string' THEN (f->>'_setMovie') END;
    NEW.meta_set_id := CASE WHEN jsonb_typeof(f->'_setId')='string' THEN (f->>'_setId') END;
    NEW.meta_episode_fallback := CASE WHEN jsonb_typeof(f->'_episodeFallback')='string' THEN (f->>'_episodeFallback') END;
    NEW.meta_release_name := CASE WHEN jsonb_typeof(f->'_releaseName')='string' THEN (f->>'_releaseName') END;
    NEW.meta_source_aliases := CASE WHEN jsonb_typeof(f->'_sourceAliases')='string' THEN (f->>'_sourceAliases') END;
    NEW.meta_aliases := CASE WHEN jsonb_typeof(f->'aliases')='string' THEN (f->>'aliases') END;
    NEW.meta_rating := CASE WHEN jsonb_typeof(f->'rating')='string' THEN (f->>'rating') END;
    NEW.meta_votes := CASE WHEN jsonb_typeof(f->'votes')='string' THEN (f->>'votes') END;
    NEW.meta_summary_source := CASE WHEN jsonb_typeof(f->'_summarySource')='string' THEN (f->>'_summarySource') END;
    NEW.meta_episode_summary_source := CASE WHEN jsonb_typeof(f->'_episodeSummarySource')='string' THEN (f->>'_episodeSummarySource') END;
    NEW.meta_cast := CASE WHEN jsonb_typeof(f->'cast')='string' THEN (f->>'cast') END;
    NEW.meta_voice_actors := CASE WHEN jsonb_typeof(f->'voice_actors')='string' THEN (f->>'voice_actors') END;
    NEW.meta_actresses := CASE WHEN jsonb_typeof(f->'actresses')='string' THEN (f->>'actresses') END;
    NEW.meta_actors := CASE WHEN jsonb_typeof(f->'actors')='string' THEN (f->>'actors') END;
    NEW.meta_other_cast := CASE WHEN jsonb_typeof(f->'other_cast')='string' THEN (f->>'other_cast') END;
    NEW.meta_director := CASE WHEN jsonb_typeof(f->'director')='string' THEN (f->>'director') END;
    NEW.meta_writer := CASE WHEN jsonb_typeof(f->'writer')='string' THEN (f->>'writer') END;
    NEW.meta_studio := CASE WHEN jsonb_typeof(f->'studio')='string' THEN (f->>'studio') END;
    NEW.meta_tagline := CASE WHEN jsonb_typeof(f->'tagline')='string' THEN (f->>'tagline') END;
    NEW.meta_automatic := CASE WHEN jsonb_typeof(f->'_automatic')='boolean' THEN (f->>'_automatic')::boolean END;
    NEW.meta_verified_title := CASE WHEN jsonb_typeof(f->'_verifiedTitle')='boolean' THEN (f->>'_verifiedTitle')::boolean END;
    NEW.meta_verified_original := CASE WHEN jsonb_typeof(f->'_verifiedOriginal')='boolean' THEN (f->>'_verifiedOriginal')::boolean END;
    NEW.meta_inferred_chapter := CASE WHEN jsonb_typeof(f->'_inferredChapter')='boolean' THEN (f->>'_inferredChapter')::boolean END;

    NEW.episode_air_date := mymedia.iso_day(f->>'episodeAirDate');
    f := f - ARRAY(SELECT key FROM jsonb_each(f) WHERE
        (jsonb_typeof(value)='string' AND key IN (
            'title','original','summary','date','filmingDate','episodeTitle','episodeSummary',
            'seasonTitle','still','poster','seasonPoster','backdrop','landscape','logo',
            'gallery','genres','characters','country','language','status','movieSeries',
            'mediaType','groupId','bangumiId','_tmdbHint','_setMovie','_setId','_episodeFallback',
            '_releaseName','_sourceAliases','aliases','rating','votes','_summarySource','_episodeSummarySource',
            'cast','voice_actors','actresses','actors','other_cast','director','writer',
            'studio','tagline',
            'tags','companies','distributors','voices','directors','classification','runtime','duration','resolution','episodeCount','seasonCount'))
        OR (jsonb_typeof(value)='boolean' AND key IN ('_automatic','_verifiedTitle','_verifiedOriginal','_inferredChapter'))
        OR (key='episodeAirDate' AND NEW.episode_air_date IS NOT NULL));

    -- No child rows can exist before the one-time backfill.
    IF TG_OP='UPDATE' AND TG_NARGS=0 THEN
        DELETE FROM mymedia.catalog_identifier WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_credit WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_translation WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_rating WHERE item_id=NEW.id;
    END IF;
    IF jsonb_typeof(f->'_credits')='array' AND NOT jsonb_path_exists(f->'_credits','$[*] ? (@.type() != "object")') THEN
        INSERT INTO mymedia.catalog_credit
        SELECT NEW.id,n,entry->>'id',entry->>'name',entry->>'role',entry->>'character',
            entry-ARRAY(SELECT key FROM jsonb_each(entry)
                WHERE key IN ('id','name','role','character') AND jsonb_typeof(value)='string')
        FROM jsonb_array_elements(f->'_credits') WITH ORDINALITY a(entry,n);
        IF jsonb_array_length(f->'_credits')>0 THEN f := f-'_credits'; END IF;
    END IF;
    FOR k,v IN SELECT key,value FROM jsonb_each(f) WHERE jsonb_typeof(value)='string' LOOP
        IF k IN ('tmdb','imdb','tvdb','wikidata','tvmaze') THEN
            INSERT INTO mymedia.catalog_identifier VALUES(NEW.id,k,f->>k);
            f := f-k;
        ELSIF k ~ '^[a-zA-Z0-9]+(Score|Votes)$' THEN
            INSERT INTO mymedia.catalog_rating AS r VALUES(NEW.id,left(k,-5),
                CASE WHEN right(k,5)='Score' THEN f->>k END,
                CASE WHEN right(k,5)='Votes' THEN f->>k END)
            ON CONFLICT(item_id,provider) DO UPDATE
            SET score=coalesce(excluded.score,r.score), votes=coalesce(excluded.votes,r.votes);
            f := f-k;
        END IF;
    END LOOP;
    src := f->'_machineSource'; dst := f->'_machine'; lang := f->'_machineTarget';
    IF coalesce(jsonb_typeof(src),'object')='object' AND coalesce(jsonb_typeof(dst),'object')='object'
        AND coalesce(jsonb_typeof(lang),'object')='object' THEN
        FOR k IN SELECT jsonb_object_keys(coalesce(src,'{}')||coalesce(dst,'{}')||coalesce(lang,'{}')) LOOP
            IF coalesce(jsonb_typeof(src->k),'string')='string' AND coalesce(jsonb_typeof(dst->k),'string')='string'
                AND coalesce(jsonb_typeof(lang->k),'string')='string' THEN
                INSERT INTO mymedia.catalog_translation VALUES(NEW.id,k,src->>k,dst->>k,lang->>k);
                src := src-k; dst := dst-k; lang := lang-k;
            END IF;
        END LOOP;
        IF src IS NOT NULL THEN f:=jsonb_set(f,'{_machineSource}',src); END IF;
        IF dst IS NOT NULL THEN f:=jsonb_set(f,'{_machine}',dst); END IF;
        IF lang IS NOT NULL THEN f:=jsonb_set(f,'{_machineTarget}',lang); END IF;
    END IF;
    NEW.metadata_extra := mymedia.extensions(f);
    RETURN NEW;
END $_$;

CREATE OR REPLACE FUNCTION mymedia.unpack_probe() RETURNS trigger
    LANGUAGE plpgsql
    AS $_$
DECLARE
    data jsonb := mymedia.wire(NEW.probe_extra);
    known jsonb;
BEGIN
    IF TG_OP='UPDATE' AND OLD.has_tracks THEN DELETE FROM mymedia.catalog_track WHERE item_id=NEW.id; END IF;
    NEW.has_tracks := coalesce(jsonb_typeof(data->'tracks')='array',false);
    IF NEW.has_tracks THEN
        INSERT INTO mymedia.catalog_track SELECT * FROM mymedia.track_rows(NEW.id,data->'tracks');
        data := data-'tracks';
    END IF;
    IF data IS NULL THEN NEW.probe:=NULL; RETURN NEW; END IF;
    IF jsonb_typeof(data)<>'object' THEN RAISE EXCEPTION 'Invalid probe for %', NEW.id; END IF;
    SELECT coalesce(jsonb_object_agg(key,value),'{}') INTO known FROM jsonb_each(data)
    WHERE (key IN ('video','resolution','container','range','hdr','mandarin','chinese','sidecar','atmos','captionReview','subtitleTarget','pixelFormat','videoProfile','frameRate','hdrFormat') AND jsonb_typeof(value)='string')
       OR (key IN ('duration','width','height','bitrate','videoBitrate','fileBytes') AND jsonb_typeof(value)='number'
           AND (key='duration' OR value::text ~ '^[0-9]{1,18}$')
           AND (key NOT IN ('width','height') OR length(value::text)<=9))
       OR (key IN ('audio','trackLabels') AND jsonb_typeof(value)='array'
           AND NOT jsonb_path_exists(value,'$[*] ? (@.type() != "string")'));
    NEW.probe := jsonb_populate_record(NULL::mymedia.probe,known);
    NEW.probe_extra := mymedia.probe_supplement(data-ARRAY(SELECT jsonb_object_keys(known)));
    RETURN NEW;
END $_$;

CREATE VIEW mymedia.episode_mapping AS
SELECT a.bangumi_episode,a.bangumi, t.target AS single_target FROM mymedia.anime_episode a
LEFT JOIN mymedia.episode_target t ON t.bangumi_episode=a.bangumi_episode AND t.position=1
    AND NOT EXISTS(SELECT FROM mymedia.episode_target b WHERE b.bangumi_episode=a.bangumi_episode AND b.position=2);

CREATE VIEW mymedia.subject_mapping AS
SELECT a.bangumi, t.target AS single_target FROM mymedia.anime_subject a
LEFT JOIN mymedia.subject_target t ON t.bangumi=a.bangumi AND t.position=1
    AND NOT EXISTS(SELECT FROM mymedia.subject_target b WHERE b.bangumi=a.bangumi AND b.position=2);

CREATE VIEW mymedia.anime_quarters AS
 SELECT a.*,date_trunc('quarter',premiere::timestamp)::date quarter_start,
    (SELECT count(*)::int FROM mymedia.anime_broadcast b WHERE b.subject=a.subject) listed,
    m.single_target
 FROM mymedia.anime_catalog a LEFT JOIN mymedia.subject_mapping m ON m.bangumi=a.subject
 WHERE premiere IS NOT NULL;

CREATE VIEW mymedia.catalog AS
    SELECT c.*, mymedia.metadata_json(c) fields, mymedia.probe_json(c) media_info,
        coalesce((SELECT jsonb_agg(mymedia.content_json(t) ORDER BY position)
            FROM mymedia.catalog_content t WHERE t.item_id=c.id),'[]') contents
    FROM mymedia.catalog_item c;

CREATE VIEW mymedia.catalog_card_source AS
SELECT id,library_id,series,year,season,episode,provider,external_id,
       coalesce(nullif(series,''),path) AS name,
       coalesce(nullif(meta_title,''),nullif(series,''),'') AS title,
       substring(path from '(?i)\[tmdbid=([0-9]+)\]') AS tag,
       coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
                mymedia.work_key(library_id,series,year,id)) AS identity,
       mymedia.catalog_subject(provider,external_id,meta_bangumi_id) AS subject,
       coalesce(meta_group_id,'') AS mapping,
       thumbnail,root,missing_since,held,problem<>'' AS broken,
       claim IS NOT NULL AS active,refresh_at
FROM mymedia.catalog WHERE NOT removed;

CREATE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce((mapped.t).season::text,season) season,coalesce((mapped.t).episode::text,episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified,e.single_target) t FROM mymedia.anime_identification i LEFT JOIN mymedia.episode_mapping e USING(bangumi_episode)
        JOIN mymedia.catalog c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND (i.verified).tmdb_id::text=card.external_id) OR (e.single_target IS DISTINCT FROM NULL
        AND (e.single_target).kind='tv' AND (e.single_target).tmdb_id::text=card.external_id AND (i.verified IS NULL OR i.verified=e.single_target))) AND coalesce(card.tag,c.meta_tmdb_hint,card.external_id)=card.external_id AND c.episode_air_date=i.air
      ) mapped ON true;

CREATE VIEW mymedia.metadata_checks AS
WITH items AS (
 SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,
 c.episode_air_date::text air,c.meta_episode_title title,c.meta_episode_summary summary,
 c.meta_still still,i.bangumi_episode,i.air::text expected,e.single_target,i.verified,c.note,
 coalesce(CASE WHEN c.provider='tmdb' THEN nullif(c.external_id,'') END,c.meta_tmdb_hint,substring(c.path from '(?i)\[tmdbid=([0-9]+)\]')) tag,c.library_id
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.episode_mapping e ON e.bangumi_episode=i.bangumi_episode
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('anime','tv','series') AND c.episode<>'' AND c.season<>''
), checked AS (
 SELECT id,series,season,episode,revision,bangumi_episode,mymedia.episode_targets(bangumi_episode) targets,concat_ws('、',
 CASE WHEN (note LIKE '%映射%' OR note='已采集，分集资料待自动复查') OR bangumi_episode IS NOT NULL AND ((verified IS DISTINCT FROM NULL AND single_target IS DISTINCT FROM verified) OR (single_target).kind IS DISTINCT FROM 'tv' OR (single_target).tmdb_id::text IS DISTINCT FROM tag) THEN '映射冲突' END,
 CASE WHEN expected IS NOT NULL AND expected IS DISTINCT FROM air THEN '日期不符' END,
 CASE WHEN coalesce(air,'')='' THEN '缺播出日期' END,
 CASE WHEN coalesce(title,'')='' THEN '缺标题' END,
 CASE WHEN coalesce(summary,'')='' THEN '缺简介' END,
 CASE WHEN coalesce(still,'')='' THEN '缺剧照' END,
 CASE WHEN language LIKE 'zh%' AND (concat(title,summary) ~ '[ぁ-ゖ가-힣]' OR concat(title,summary) ~ '[ァ-ヺｦ-ﾟ]{4}') THEN '非中文' END,
 CASE WHEN title<>'' AND air<>'' AND min(season) OVER w<>max(season) OVER w THEN '跨季重复' END) issues
 FROM items WINDOW w AS (PARTITION BY library_id,series,provider,external_id,air,title)
)
SELECT * FROM checked WHERE issues<>'';

CREATE VIEW mymedia.metadata_quality AS
WITH classified AS (
 SELECT q.id,q.series,q.season,q.episode,q.revision,q.bangumi_episode,q.targets,
   CASE WHEN c.meta_episode_fallback IN ('zh','ja') AND l.kind='anime' AND l.language LIKE 'zh%'
        THEN array_to_string(array_remove(string_to_array(q.issues,'、'),'非中文'),'、')
        ELSE q.issues END AS issues
 FROM mymedia.metadata_checks q JOIN mymedia.catalog c ON c.id=q.id
 JOIN mymedia.library l ON l.id=c.library_id
)
SELECT * FROM classified WHERE issues<>'';

CREATE VIEW mymedia.review_file AS
 SELECT c.id,c.library_id,c.root,c.path,c.fingerprint,c.series,c.year,c.season,c.episode,c.problem,
 c.media_info,c.revision,d.digest,d.links,
 split_part(c.fingerprint,':',1)||':'||split_part(c.fingerprint,':',2) AS inode,
 split_part(c.fingerprint,':',3) AS bytes,c.probe,c.probe_extra
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.file_digest d ON d.item_id=c.id AND d.fingerprint=c.fingerprint
 WHERE NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND NOT l.retired
 AND l.kind IN ('movie','series','anime','documentary') AND c.root=ANY(l.roots)
 AND split_part(c.fingerprint,':',3) ~ '^[1-9][0-9]*$';

CREATE VIEW mymedia.episode_inventory AS
WITH sources AS (
    SELECT DISTINCT c.library_id,c.series,c.year,c.provider,c.external_id,l.language,
      CASE WHEN c.provider='bangumi' THEN c.season ELSE c.mapping END mapping
    FROM mymedia.catalog_card c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.series<>'' AND c.episode<>'' AND c.external_id<>''
), planned AS (
    SELECT s.library_id,s.series,s.year,e.season,e.episode,e.air,e.title,e.summary,g.updated
    FROM sources s JOIN mymedia.guide g USING(provider,external_id,language,mapping)
    JOIN mymedia.guide_episode e USING(provider,external_id,language,mapping)
    UNION ALL
    SELECT library_id,series,year,season,episode,
        NULL::date AS air,''::text AS title,''::text AS summary,NULL::timestamptz AS updated
    FROM mymedia.episode_override WHERE action='expected'
), episodes AS (
    SELECT DISTINCT ON (library_id,series,year,season,episode) * FROM planned
    ORDER BY library_id,series,year,season,episode,updated DESC NULLS LAST,title
), local AS (
    SELECT library_id,series,year,season::int,episode::int,count(*) versions
    FROM mymedia.inventory_card WHERE missing_since IS NULL AND NOT held
      AND season ~ '^[0-9]{1,5}$' AND episode ~ '^[0-9]{1,5}$'
    GROUP BY 1,2,3,4,5
)
SELECT e.*,coalesce(l.versions,0) versions,o.action,
    w.action IS NOT NULL AS work_ignore, s.action IS NOT NULL AS season_ignore,
    CASE WHEN w.action IS NOT NULL OR s.action IS NOT NULL OR o.action='ignore' THEN 'ignored'
         WHEN l.versions>0 OR o.action='present' THEN 'present'
         WHEN o.action='expected' THEN 'missing'
         WHEN e.air IS NULL THEN 'unknown'
         WHEN e.air>(now() AT TIME ZONE 'Asia/Shanghai')::date THEN 'upcoming'
         ELSE 'missing' END AS state
FROM episodes e LEFT JOIN local l USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override o USING(library_id,series,year,season,episode)
LEFT JOIN mymedia.episode_override w ON (w.library_id,w.series,w.year,w.season,w.episode)=(e.library_id,e.series,e.year,-1,0)
LEFT JOIN mymedia.episode_override s ON (s.library_id,s.series,s.year,s.season,s.episode)=(e.library_id,e.series,e.year,e.season,0);

CREATE FUNCTION mymedia.subtitle_identity(l mymedia.library, c mymedia.catalog) RETURNS text
    LANGUAGE sql STABLE STRICT PARALLEL SAFE
    AS $$
    SELECT encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,c.provider,c.external_id,c.year,c.season,c.episode,
        c.meta_title,c.meta_original,c.meta_date,
        ('title'=ANY(c.locked) OR c.meta_verified_title IS NOT TRUE)::text,
        ('original'=ANY(c.locked) OR c.meta_verified_original IS NOT TRUE)::text
    ]::text,'UTF8')),'hex')
$$;

CREATE TRIGGER metadata_time BEFORE UPDATE OF metadata_extra ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.metadata_time();

CREATE TRIGGER sync_catalog_card AFTER INSERT OR DELETE OR UPDATE OF library_id, series, year, season, episode, provider, external_id, metadata_extra, meta_title, meta_bangumi_id, meta_group_id, path, thumbnail, root, missing_since, held, problem, claim, refresh_at, removed ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.sync_catalog_card();

CREATE TRIGGER unpack_metadata BEFORE INSERT OR UPDATE OF metadata_extra ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.unpack_metadata();

CREATE TRIGGER unpack_probe BEFORE INSERT OR UPDATE OF probe_extra ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.unpack_probe();

-- upgrade to 34
-- Native parameters and result rows. The caller owns the transaction.
CREATE TYPE mymedia.text_pair AS (key text,value text);
CREATE TYPE mymedia.missing_work AS (series text,year text,episodes text);
CREATE TYPE mymedia.gap_filter AS (include boolean,works mymedia.missing_work[]);
CREATE TYPE mymedia.maintenance_input AS (action text,id text,enabled boolean,source text,target text,mode text,revision bigint,bid integer,air text);
CREATE TYPE mymedia.harvest_filter AS (action text,library uuid,id uuid,ids uuid[],batch text,status text,kind text,language text,q text,"offset" integer,provider text,external text,targets mymedia.harvest_target[],missing text);
CREATE TYPE mymedia.harvest_completion AS (id uuid,claim uuid,status text,candidates mymedia.harvest_candidate[],note text,record mymedia.harvest_result);
CREATE TYPE mymedia.sample_peer AS (id uuid,stamp text);
CREATE TYPE mymedia.plan_entry AS (path text,target text,target_present boolean,details mymedia.file_details);

CREATE FUNCTION mymedia.store_matches(item uuid, peers mymedia.sample_peer[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.sample_match WHERE item_id=item;
    INSERT INTO mymedia.sample_match SELECT item,n,id,stamp
    FROM unnest(peers) WITH ORDINALITY p(id,stamp,n);
END $$;

CREATE FUNCTION mymedia.confirm_request(r mymedia.harvest_request, source text, ref text, confirmed boolean)
RETURNS mymedia.harvest_request LANGUAGE plpgsql IMMUTABLE AS $$
BEGIN
    r.provider:=source;
    r.external:=ref;
    r.confirmed:=confirmed;
    r._extensions:=ARRAY(SELECT e FROM unnest(r._extensions) e WHERE path[1] NOT IN ('provider','external','confirmed'));
    RETURN r;
END $$;
CREATE TYPE mymedia.sidecar_entry AS (path text,sidecar text,target boolean);
CREATE TYPE mymedia.subtitle_input AS (path text,arrival boolean,previous_fp text,timing_source text,upgrade_from text);
CREATE TYPE mymedia.segment_input AS (kind text,"start" float8,"end" float8,theme boolean,bounded boolean,"manualOnly" boolean,"protectedFrom" float8,reference uuid,"referenceVersion" text,"referenceEpisode" text);
CREATE TYPE mymedia.mark_input AS (kind text,suppressed boolean,"start" float8,"end" float8,locked boolean,source text,manual_only boolean);
CREATE TYPE mymedia.mark_change AS (id uuid,version text,revision bigint,edits mymedia.mark_input[]);
CREATE TYPE mymedia.collection_input AS (key text,title text,"originalTitle" text,date text,poster text,_extensions mymedia.extension_field[]);
CREATE TYPE mymedia.guide_input AS (season integer,episode integer,air text,title text,summary text,_extensions mymedia.extension_field[]);
CREATE TYPE mymedia.relation_input AS (id text,title text,relation text,_extensions mymedia.extension_field[]);
CREATE TYPE mymedia.broadcast_input AS (id integer,number integer,air text,_extensions mymedia.extension_field[]);
CREATE TYPE mymedia.show_input AS (subject integer,title text,original text,platform text,premiere date,expected integer,sequels integer[],episodes mymedia.broadcast_input[]);
CREATE TYPE mymedia.subject_input AS (bangumi integer,targets mymedia.tmdb_target[]);
CREATE TYPE mymedia.episode_input AS (bangumi_episode integer,bangumi integer,targets mymedia.tmdb_target[]);
CREATE TYPE mymedia.imdb_input AS (id text,score text,votes text);
CREATE TYPE mymedia.collection_change AS (key text,title text,hidden boolean,added text[],excluded text[],"order" text[]);

CREATE FUNCTION mymedia.store_shows(batch mymedia.show_input[]) RETURNS void LANGUAGE sql AS $$
    INSERT INTO mymedia.anime_catalog
    SELECT subject,title,original,platform,premiere,expected,sequels FROM unnest(batch);
    INSERT INTO mymedia.anime_broadcast
    SELECT subject,n,id,number,mymedia.iso_day(air),_extensions
    FROM unnest(batch) a, unnest(a.episodes) WITH ORDINALITY e(id,number,air,_extensions,n)
$$;

CREATE FUNCTION mymedia.store_marks(item uuid, fp text, edits mymedia.mark_input[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.skip_mark WHERE item_id=item AND version=fp;
    INSERT INTO mymedia.skip_mark SELECT item,fp,m.* FROM unnest(edits) m;
END $$;

CREATE FUNCTION mymedia.store_edits(lib uuid, edits mymedia.collection_change[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.collection_edit WHERE library_id=lib;
    INSERT INTO mymedia.collection_edit
    SELECT lib,key,title,coalesce(hidden,false),"order" IS NOT NULL FROM unnest(edits);
    INSERT INTO mymedia.collection_member
    SELECT lib,key,op,n,part FROM unnest(edits),
        LATERAL (VALUES ('added',added),('excluded',excluded),('order',"order")) v(op,parts),
        unnest(parts) WITH ORDINALITY p(part,n);
END $$;

CREATE FUNCTION mymedia.store_relations(s text, entries mymedia.relation_input[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO mymedia.bangumi_relations(subject) VALUES(s)
    ON CONFLICT(subject) DO UPDATE SET updated=now();
    DELETE FROM mymedia.anime_relation WHERE subject=s;
    INSERT INTO mymedia.anime_relation SELECT s,n,id,title,relation,_extensions
    FROM unnest(entries) WITH ORDINALITY t(id,title,relation,_extensions,n);
END $$;

CREATE FUNCTION mymedia.store_collection(x text,l text,name text,image text,background text,description text,parts mymedia.collection_input[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO mymedia.collection_source(external_id,language,title,poster,backdrop,summary)
    VALUES(x,l,name,image,background,description) ON CONFLICT(external_id,language) DO UPDATE SET
        title=excluded.title,poster=excluded.poster,backdrop=excluded.backdrop,
        summary=excluded.summary,updated=now();
    DELETE FROM mymedia.collection_part WHERE external_id=x AND language=l;
    INSERT INTO mymedia.collection_part SELECT x,l,n,key,title,original,released,poster,_extensions
    FROM unnest(parts) WITH ORDINALITY t(key,title,original,released,poster,_extensions,n);
END $$;

CREATE FUNCTION mymedia.store_guide(p text,x text,l text,m text,entries mymedia.guide_input[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO mymedia.guide(provider,external_id,language,mapping) VALUES(p,x,l,m)
    ON CONFLICT(provider,external_id,language,mapping) DO UPDATE SET updated=now();
    DELETE FROM mymedia.guide_episode WHERE (provider,external_id,language,mapping)=(p,x,l,m);
    INSERT INTO mymedia.guide_episode SELECT p,x,l,m,n,season,episode,mymedia.iso_day(air),title,summary,_extensions
    FROM unnest(entries) WITH ORDINALITY t(season,episode,air,title,summary,_extensions,n);
END $$;

-- Catalog attributes remain in columns and child tables. Only variable
-- provider fields use extension paths. The query projection is also used
-- to merge a partial edit under the row lock without losing other fields.
CREATE FUNCTION mymedia.attribute(k text,v text) RETURNS mymedia.extension_field
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT ARRAY[k], 'string'::mymedia.extension_kind,v,NULL::numeric,NULL::boolean
$$;

CREATE FUNCTION mymedia.field_rows(c mymedia.catalog_item)
RETURNS mymedia.extension_field[] LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT c.metadata_extra || ARRAY(
      SELECT mymedia.attribute(k,v) FROM (VALUES
        ('title',c.meta_title::text),
        ('original',c.meta_original::text),
        ('summary',c.meta_summary::text),
        ('date',c.meta_date::text),
        ('filmingDate',c.meta_filming_date::text),
        ('episodeTitle',c.meta_episode_title::text),
        ('episodeSummary',c.meta_episode_summary::text),
        ('seasonTitle',c.meta_season_title::text),
        ('still',c.meta_still::text),
        ('poster',c.meta_poster::text),
        ('seasonPoster',c.meta_season_poster::text),
        ('backdrop',c.meta_backdrop::text),
        ('landscape',c.meta_landscape::text),
        ('logo',c.meta_logo::text),
        ('gallery',c.meta_gallery::text),
        ('genres',c.meta_genres::text),
        ('characters',c.meta_characters::text),
        ('country',c.meta_country::text),
        ('language',c.meta_language::text),
        ('status',c.meta_status::text),
        ('movieSeries',c.meta_movie_series::text),
        ('mediaType',c.meta_media_type::text),
        ('groupId',c.meta_group_id::text),
        ('bangumiId',c.meta_bangumi_id::text),
        ('_tmdbHint',c.meta_tmdb_hint::text),
        ('_setMovie',c.meta_set_movie::text),
        ('_setId',c.meta_set_id::text),
        ('_episodeFallback',c.meta_episode_fallback::text),
        ('_releaseName',c.meta_release_name::text),
        ('_sourceAliases',c.meta_source_aliases::text),
        ('aliases',c.meta_aliases::text),
        ('rating',c.meta_rating::text),
        ('votes',c.meta_votes::text),
        ('_summarySource',c.meta_summary_source::text),
        ('_episodeSummarySource',c.meta_episode_summary_source::text),
        ('cast',c.meta_cast::text),
        ('voice_actors',c.meta_voice_actors::text),
        ('actresses',c.meta_actresses::text),
        ('actors',c.meta_actors::text),
        ('other_cast',c.meta_other_cast::text),
        ('tags',c.meta_tags::text),
        ('companies',c.meta_companies::text),
        ('distributors',c.meta_distributors::text),
        ('voices',c.meta_voices::text),
        ('directors',c.meta_directors::text),
        ('classification',c.meta_classification::text),
        ('runtime',c.meta_runtime::text),
        ('duration',c.meta_duration::text),
        ('resolution',c.meta_resolution::text),
        ('episodeCount',c.meta_episode_count::text),
        ('seasonCount',c.meta_season_count::text),
        ('director',c.meta_director::text),
        ('writer',c.meta_writer::text),
        ('studio',c.meta_studio::text),
        ('tagline',c.meta_tagline::text),
        ('episodeAirDate',c.episode_air_date::text)
      ) a(k,v) WHERE v IS NOT NULL
      UNION ALL SELECT ROW(ARRAY[k],'boolean',NULL,NULL,v::boolean)::mymedia.extension_field FROM (VALUES
        ('_automatic',c.meta_automatic::text),
        ('_verifiedTitle',c.meta_verified_title::text),
        ('_verifiedOriginal',c.meta_verified_original::text),
        ('_inferredChapter',c.meta_inferred_chapter::text)
      ) a(k,v) WHERE v IS NOT NULL
      UNION ALL SELECT mymedia.attribute(provider,external_id) FROM mymedia.catalog_identifier WHERE item_id=c.id
      UNION ALL SELECT mymedia.attribute(k,v) FROM mymedia.catalog_rating,
        LATERAL (VALUES(provider||'Score',score),(provider||'Votes',votes)) a(k,v)
        WHERE item_id=c.id AND v IS NOT NULL
      UNION ALL SELECT ROW(ARRAY[k,field],'string',v,NULL,NULL)::mymedia.extension_field
        FROM mymedia.catalog_translation,
        LATERAL (VALUES('_machineSource',source_text),('_machine',translated),('_machineTarget',target_language)) a(k,v)
        WHERE item_id=c.id AND v IS NOT NULL
    ) || coalesce((
      SELECT ARRAY[ROW(ARRAY['_credits'],'array',NULL,NULL,NULL)::mymedia.extension_field] ||
        array_agg(ROW(ARRAY['_credits',(position-1)::text]||attr.path,attr.kind,attr.string_value,
            attr.number_value,attr.boolean_value)::mymedia.extension_field ORDER BY position,n)
      FROM mymedia.catalog_credit,
        LATERAL unnest(ARRAY[ROW('{}','object',NULL,NULL,NULL)::mymedia.extension_field,
         mymedia.attribute('id',person_id),mymedia.attribute('name',name),
         mymedia.attribute('role',role),mymedia.attribute('character',character_name)]||extra)
         WITH ORDINALITY attr(path,kind,string_value,number_value,boolean_value,n)
      WHERE item_id=c.id AND attr.kind IS NOT NULL
    ),'{}')
$$;

CREATE FUNCTION mymedia.value_of(attrs mymedia.extension_field[],k text) RETURNS text
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
    SELECT string_value FROM unnest(attrs) WHERE path=ARRAY[k] LIMIT 1
$$;

CREATE OR REPLACE FUNCTION mymedia.metadata_time() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE prior mymedia.extension_field[]:=mymedia.field_rows(OLD);
BEGIN
    IF NOT (prior @> NEW.metadata_extra AND NEW.metadata_extra @> prior) THEN NEW.changed_at:=now(); END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION mymedia.unpack_metadata() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    fields mymedia.extension_field[]:=NEW.metadata_extra;
    e mymedia.extension_field;
    k text;
    credits boolean;
BEGIN
    NEW.metadata_extra:='{}';
    IF TG_OP='UPDATE' THEN
        DELETE FROM mymedia.catalog_identifier WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_credit WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_translation WHERE item_id=NEW.id;
        DELETE FROM mymedia.catalog_rating WHERE item_id=NEW.id;
        NEW.meta_title:=NULL;
        NEW.meta_original:=NULL;
        NEW.meta_summary:=NULL;
        NEW.meta_date:=NULL;
        NEW.meta_filming_date:=NULL;
        NEW.meta_episode_title:=NULL;
        NEW.meta_episode_summary:=NULL;
        NEW.meta_season_title:=NULL;
        NEW.meta_still:=NULL;
        NEW.meta_poster:=NULL;
        NEW.meta_season_poster:=NULL;
        NEW.meta_backdrop:=NULL;
        NEW.meta_landscape:=NULL;
        NEW.meta_logo:=NULL;
        NEW.meta_gallery:=NULL;
        NEW.meta_genres:=NULL;
        NEW.meta_characters:=NULL;
        NEW.meta_country:=NULL;
        NEW.meta_language:=NULL;
        NEW.meta_status:=NULL;
        NEW.meta_movie_series:=NULL;
        NEW.meta_media_type:=NULL;
        NEW.meta_group_id:=NULL;
        NEW.meta_bangumi_id:=NULL;
        NEW.meta_tmdb_hint:=NULL;
        NEW.meta_set_movie:=NULL;
        NEW.meta_set_id:=NULL;
        NEW.meta_episode_fallback:=NULL;
        NEW.meta_release_name:=NULL;
        NEW.meta_source_aliases:=NULL;
        NEW.meta_aliases:=NULL;
        NEW.meta_rating:=NULL;
        NEW.meta_votes:=NULL;
        NEW.meta_summary_source:=NULL;
        NEW.meta_episode_summary_source:=NULL;
        NEW.meta_cast:=NULL;
        NEW.meta_voice_actors:=NULL;
        NEW.meta_actresses:=NULL;
        NEW.meta_actors:=NULL;
        NEW.meta_other_cast:=NULL;
        NEW.meta_tags:=NULL;
        NEW.meta_companies:=NULL;
        NEW.meta_distributors:=NULL;
        NEW.meta_voices:=NULL;
        NEW.meta_directors:=NULL;
        NEW.meta_classification:=NULL;
        NEW.meta_runtime:=NULL;
        NEW.meta_duration:=NULL;
        NEW.meta_resolution:=NULL;
        NEW.meta_episode_count:=NULL;
        NEW.meta_season_count:=NULL;
        NEW.meta_director:=NULL;
        NEW.meta_writer:=NULL;
        NEW.meta_studio:=NULL;
        NEW.meta_tagline:=NULL;
        NEW.meta_automatic:=NULL;
        NEW.meta_verified_title:=NULL;
        NEW.meta_verified_original:=NULL;
        NEW.meta_inferred_chapter:=NULL;
        NEW.episode_air_date:=NULL;
    END IF;
    IF cardinality(fields)=0 THEN RETURN NEW; END IF;
    credits:=EXISTS(SELECT FROM unnest(fields) WHERE path=ARRAY['_credits'] AND kind='array')
      AND EXISTS(SELECT FROM unnest(fields) WHERE path[1]='_credits' AND cardinality(path)=2)
      AND NOT EXISTS(SELECT FROM unnest(fields) WHERE path[1]='_credits' AND cardinality(path)=2 AND kind<>'object');
    IF credits THEN
        INSERT INTO mymedia.catalog_credit
        SELECT NEW.id,path[2]::integer+1,
            max(string_value) FILTER (WHERE path[3]='id' AND cardinality(path)=3),
            max(string_value) FILTER (WHERE path[3]='name' AND cardinality(path)=3),
            max(string_value) FILTER (WHERE path[3]='role' AND cardinality(path)=3),
            max(string_value) FILTER (WHERE path[3]='character' AND cardinality(path)=3),
            coalesce(array_agg(ROW(path[3:],kind,string_value,number_value,boolean_value)::mymedia.extension_field ORDER BY n)
                FILTER (WHERE cardinality(path)>2 AND NOT (cardinality(path)=3 AND kind='string'
                    AND path[3] IN ('id','name','role','character'))),'{}')
        FROM unnest(fields) WITH ORDINALITY t(path,kind,string_value,number_value,boolean_value,n)
        WHERE path[1]='_credits' AND cardinality(path)>1 GROUP BY path[2];
    END IF;
    FOREACH e IN ARRAY fields LOOP
        k:=e.path[1];
        IF k='_credits' AND credits THEN CONTINUE; END IF;
        IF cardinality(e.path)=1 AND e.kind='string' THEN
            CASE k
                WHEN 'title' THEN NEW.meta_title:=e.string_value;
                WHEN 'original' THEN NEW.meta_original:=e.string_value;
                WHEN 'summary' THEN NEW.meta_summary:=e.string_value;
                WHEN 'date' THEN NEW.meta_date:=e.string_value;
                WHEN 'filmingDate' THEN NEW.meta_filming_date:=e.string_value;
                WHEN 'episodeTitle' THEN NEW.meta_episode_title:=e.string_value;
                WHEN 'episodeSummary' THEN NEW.meta_episode_summary:=e.string_value;
                WHEN 'seasonTitle' THEN NEW.meta_season_title:=e.string_value;
                WHEN 'still' THEN NEW.meta_still:=e.string_value;
                WHEN 'poster' THEN NEW.meta_poster:=e.string_value;
                WHEN 'seasonPoster' THEN NEW.meta_season_poster:=e.string_value;
                WHEN 'backdrop' THEN NEW.meta_backdrop:=e.string_value;
                WHEN 'landscape' THEN NEW.meta_landscape:=e.string_value;
                WHEN 'logo' THEN NEW.meta_logo:=e.string_value;
                WHEN 'gallery' THEN NEW.meta_gallery:=e.string_value;
                WHEN 'genres' THEN NEW.meta_genres:=e.string_value;
                WHEN 'characters' THEN NEW.meta_characters:=e.string_value;
                WHEN 'country' THEN NEW.meta_country:=e.string_value;
                WHEN 'language' THEN NEW.meta_language:=e.string_value;
                WHEN 'status' THEN NEW.meta_status:=e.string_value;
                WHEN 'movieSeries' THEN NEW.meta_movie_series:=e.string_value;
                WHEN 'mediaType' THEN NEW.meta_media_type:=e.string_value;
                WHEN 'groupId' THEN NEW.meta_group_id:=e.string_value;
                WHEN 'bangumiId' THEN NEW.meta_bangumi_id:=e.string_value;
                WHEN '_tmdbHint' THEN NEW.meta_tmdb_hint:=e.string_value;
                WHEN '_setMovie' THEN NEW.meta_set_movie:=e.string_value;
                WHEN '_setId' THEN NEW.meta_set_id:=e.string_value;
                WHEN '_episodeFallback' THEN NEW.meta_episode_fallback:=e.string_value;
                WHEN '_releaseName' THEN NEW.meta_release_name:=e.string_value;
                WHEN '_sourceAliases' THEN NEW.meta_source_aliases:=e.string_value;
                WHEN 'aliases' THEN NEW.meta_aliases:=e.string_value;
                WHEN 'rating' THEN NEW.meta_rating:=e.string_value;
                WHEN 'votes' THEN NEW.meta_votes:=e.string_value;
                WHEN '_summarySource' THEN NEW.meta_summary_source:=e.string_value;
                WHEN '_episodeSummarySource' THEN NEW.meta_episode_summary_source:=e.string_value;
                WHEN 'cast' THEN NEW.meta_cast:=e.string_value;
                WHEN 'voice_actors' THEN NEW.meta_voice_actors:=e.string_value;
                WHEN 'actresses' THEN NEW.meta_actresses:=e.string_value;
                WHEN 'actors' THEN NEW.meta_actors:=e.string_value;
                WHEN 'other_cast' THEN NEW.meta_other_cast:=e.string_value;
                WHEN 'tags' THEN NEW.meta_tags:=e.string_value;
                WHEN 'companies' THEN NEW.meta_companies:=e.string_value;
                WHEN 'distributors' THEN NEW.meta_distributors:=e.string_value;
                WHEN 'voices' THEN NEW.meta_voices:=e.string_value;
                WHEN 'directors' THEN NEW.meta_directors:=e.string_value;
                WHEN 'classification' THEN NEW.meta_classification:=e.string_value;
                WHEN 'runtime' THEN NEW.meta_runtime:=e.string_value;
                WHEN 'duration' THEN NEW.meta_duration:=e.string_value;
                WHEN 'resolution' THEN NEW.meta_resolution:=e.string_value;
                WHEN 'episodeCount' THEN NEW.meta_episode_count:=e.string_value;
                WHEN 'seasonCount' THEN NEW.meta_season_count:=e.string_value;
                WHEN 'director' THEN NEW.meta_director:=e.string_value;
                WHEN 'writer' THEN NEW.meta_writer:=e.string_value;
                WHEN 'studio' THEN NEW.meta_studio:=e.string_value;
                WHEN 'tagline' THEN NEW.meta_tagline:=e.string_value;
                WHEN 'episodeAirDate' THEN
                    NEW.episode_air_date:=mymedia.iso_day(e.string_value);
                    IF NEW.episode_air_date IS NULL THEN NEW.metadata_extra:=array_append(NEW.metadata_extra,e); END IF;
                ELSE
                    IF k IN ('tmdb','imdb','tvdb','wikidata','tvmaze') THEN
                        INSERT INTO mymedia.catalog_identifier VALUES(NEW.id,k,e.string_value);
                    ELSIF k ~ '^[a-zA-Z0-9]+(Score|Votes)$' THEN
                        INSERT INTO mymedia.catalog_rating AS r VALUES(NEW.id,left(k,-5),
                            CASE WHEN right(k,5)='Score' THEN e.string_value END,
                            CASE WHEN right(k,5)='Votes' THEN e.string_value END)
                        ON CONFLICT(item_id,provider) DO UPDATE
                        SET score=coalesce(excluded.score,r.score), votes=coalesce(excluded.votes,r.votes);
                    ELSE NEW.metadata_extra:=array_append(NEW.metadata_extra,e); END IF;
            END CASE;
        ELSIF cardinality(e.path)=1 AND e.kind='boolean' THEN
            CASE k
                WHEN '_automatic' THEN NEW.meta_automatic:=e.boolean_value;
                WHEN '_verifiedTitle' THEN NEW.meta_verified_title:=e.boolean_value;
                WHEN '_verifiedOriginal' THEN NEW.meta_verified_original:=e.boolean_value;
                WHEN '_inferredChapter' THEN NEW.meta_inferred_chapter:=e.boolean_value;
                ELSE NEW.metadata_extra:=array_append(NEW.metadata_extra,e);
            END CASE;
        ELSIF k IN ('_machineSource','_machine','_machineTarget') AND cardinality(e.path)=2 AND e.kind='string' THEN
            INSERT INTO mymedia.catalog_translation AS t VALUES(NEW.id,e.path[2],
                CASE WHEN k='_machineSource' THEN e.string_value END,
                CASE WHEN k='_machine' THEN e.string_value END,
                CASE WHEN k='_machineTarget' THEN e.string_value END)
            ON CONFLICT(item_id,field) DO UPDATE SET source_text=coalesce(excluded.source_text,t.source_text),
                translated=coalesce(excluded.translated,t.translated),target_language=coalesce(excluded.target_language,t.target_language);
        ELSE NEW.metadata_extra:=array_append(NEW.metadata_extra,e); END IF;
    END LOOP;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION mymedia.capture_background_event() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
  label text := NEW.status;
  issue boolean := NEW.status='failed';
BEGIN
  IF TG_OP='UPDATE' AND OLD.status=NEW.status THEN
    IF TG_TABLE_NAME<>'subtitle_job' THEN RETURN NULL; END IF;
    IF (NEW.stage,NEW.detail) IS NOT DISTINCT FROM (OLD.stage,OLD.detail) THEN RETURN NULL; END IF;
  END IF;
  IF TG_TABLE_NAME='subtitle_job' THEN
    label := concat_ws(' ',label,nullif(NEW.stage,''),nullif(NEW.detail,''));
  ELSIF TG_TABLE_NAME='deep_check' AND NEW.status='done' THEN
    issue := cardinality(NEW.findings)>0;
    label := label||' '||cardinality(NEW.findings)||' 项异常';
  END IF;
  INSERT INTO mymedia.event_log(category,subject,message,warning)
    VALUES(TG_ARGV[0],NEW.item_id,left(label,2048),issue);
  RETURN NULL;
END $$;
CREATE FUNCTION mymedia.subtitle_identity(l mymedia.library,c mymedia.catalog_item) RETURNS text LANGUAGE sql IMMUTABLE AS $$
    SELECT encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,c.provider,c.external_id,c.year,c.season,c.episode,
        c.meta_title,c.meta_original,c.meta_date,
        ('title'=ANY(c.locked) OR c.meta_verified_title IS NOT TRUE)::text,
        ('original'=ANY(c.locked) OR c.meta_verified_original IS NOT TRUE)::text
    ]::text,'UTF8')),'hex')
$$;
CREATE FUNCTION mymedia.prior_work(lib uuid,source text,name text,released text,s text,episodic boolean) RETURNS mymedia.extension_field[] LANGUAGE sql STABLE AS $$
 WITH hits AS (
 SELECT provider,external_id,series,year,season,meta_group_id,added_at,id
 FROM mymedia.catalog_item WHERE library_id=lib AND NOT removed AND external_id<>''
 AND provider IN ('tmdb','tvmaze','bangumi') AND source IN ('auto',provider)
 AND NOT held AND missing_since IS NULL AND problem=''
 AND (episode<>'')=episodic AND (released='' OR year=released OR (year='' AND left(meta_date,4)=released))
 AND (provider<>'bangumi' OR season=s)
 AND (mymedia.catalog_names(series,meta_title,meta_original,meta_release_name,meta_aliases,meta_source_aliases) @> ARRAY[mymedia.name_key(name)]
      OR id IN (SELECT item_id FROM mymedia.catalog_translation WHERE field='title'
          AND length(mymedia.name_key(name))>=2 AND md5(mymedia.name_key(source_text))=md5(mymedia.name_key(name))
          AND mymedia.name_key(source_text)=mymedia.name_key(name)))
 ), chosen AS (
 SELECT * FROM hits ORDER BY added_at,id LIMIT 1
 ), groups AS (
 SELECT min(meta_group_id) AS grp,count(DISTINCT meta_group_id) AS n FROM hits WHERE season=s
 )
 SELECT array_remove(ARRAY[
    ROW(ARRAY['_remember'],'object',NULL,NULL,NULL)::mymedia.extension_field,
    ROW(ARRAY['_remember','series'],'string',series,NULL,NULL)::mymedia.extension_field,
    ROW(ARRAY['_remember','year'],'string',year,NULL,NULL)::mymedia.extension_field,
    ROW(ARRAY['_remember','provider'],'string',provider,NULL,NULL)::mymedia.extension_field,
    ROW(ARRAY['_remember','id'],'string',external_id,NULL,NULL)::mymedia.extension_field,
    CASE WHEN nullif(grp,'') IS NOT NULL THEN ROW(ARRAY['_remember','group'],'string',grp,NULL,NULL)::mymedia.extension_field END,
    mymedia.attribute('groupId',nullif(grp,'')),mymedia.attribute('_releaseName',name),
    CASE WHEN provider='tmdb' THEN mymedia.attribute('_tmdbHint',external_id) END],NULL)
 FROM chosen,groups WHERE n<=1 AND (SELECT count(DISTINCT (provider,external_id)) FROM hits)=1
$$;
CREATE TYPE mymedia.track_value AS (kind text,codec text,profile text,language text,title text,channels integer,rate text,bitrate text,_extensions mymedia.extension_field[]);
CREATE TYPE mymedia.content_value AS (title text,"group" text,line bigint,"startMs" bigint,_extensions mymedia.extension_field[]);
CREATE TYPE mymedia.scan_input AS (numbered boolean,path text,fp text,title text,season text,episode text,year text,info text,problem text,contents mymedia.content_value[],probe mymedia.probe,supplement mymedia.probe_supplement,tracks mymedia.track_value[]);
CREATE TYPE mymedia.identification_input AS (bid integer,air date,target mymedia.tmdb_target);

CREATE FUNCTION mymedia.tracks(item uuid) RETURNS mymedia.track_value[]
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT ARRAY(SELECT ROW(kind,codec,profile,language,title,channels,rate,bitrate,extra)::mymedia.track_value
        FROM mymedia.catalog_track WHERE item_id=item ORDER BY position)
$$;

CREATE FUNCTION mymedia.scan_inventory(lib uuid,batch mymedia.scan_input[]) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.catalog_content t USING mymedia.catalog_item c,unnest(batch) b
    WHERE c.library_id=lib AND c.path=b.path AND t.item_id=c.id;
    DELETE FROM mymedia.catalog_track t USING mymedia.catalog_item c,unnest(batch) b
    WHERE c.library_id=lib AND c.path=b.path AND t.item_id=c.id;
    INSERT INTO mymedia.catalog_content
    SELECT c.id,n,t.title,t.section,t.line,t.start_ms,t.extra
    FROM unnest(batch) b JOIN mymedia.catalog_item c ON c.library_id=lib AND c.path=b.path,
        unnest(b.contents) WITH ORDINALITY t(title,section,line,start_ms,extra,n);
    INSERT INTO mymedia.catalog_track
    SELECT c.id,n,t.kind,t.codec,t.profile,t.language,t.title,t.channels,t.rate,t.bitrate,t.extra
    FROM unnest(batch) b JOIN mymedia.catalog_item c ON c.library_id=lib AND c.path=b.path,
        unnest(b.tracks) WITH ORDINALITY t(kind,codec,profile,language,title,channels,rate,bitrate,extra,n);
END $$;

DROP TRIGGER unpack_probe ON mymedia.catalog_item;

CREATE FUNCTION mymedia.merge_probe(current_info mymedia.probe, fallback mymedia.probe)
RETURNS mymedia.probe LANGUAGE sql IMMUTABLE AS $$
    SELECT coalesce(current_info.video,fallback.video),
        coalesce(current_info.resolution,fallback.resolution),
        coalesce(current_info.container,fallback.container),
        coalesce(current_info.range,fallback.range),
        coalesce(current_info.hdr,fallback.hdr),
        coalesce(current_info.mandarin,fallback.mandarin),
        coalesce(current_info.chinese,fallback.chinese),
        coalesce(current_info.sidecar,fallback.sidecar),
        coalesce(current_info.atmos,fallback.atmos),
        coalesce(current_info."captionReview",fallback."captionReview"),
        coalesce(current_info."subtitleTarget",fallback."subtitleTarget"),
        coalesce(current_info."pixelFormat",fallback."pixelFormat"),
        coalesce(current_info."videoProfile",fallback."videoProfile"),
        coalesce(current_info."frameRate",fallback."frameRate"),
        coalesce(current_info."hdrFormat",fallback."hdrFormat"),
        coalesce(current_info.duration,fallback.duration),
        coalesce(current_info.width,fallback.width),
        coalesce(current_info.height,fallback.height),
        coalesce(current_info.bitrate,fallback.bitrate),
        coalesce(current_info."videoBitrate",fallback."videoBitrate"),
        coalesce(current_info."fileBytes",fallback."fileBytes"),
        coalesce(current_info.audio,fallback.audio),
        coalesce(current_info."trackLabels",fallback."trackLabels")
$$;

CREATE FUNCTION mymedia.rescan_probe(current_info mymedia.probe, prior mymedia.probe)
RETURNS mymedia.probe LANGUAGE plpgsql IMMUTABLE AS $$
BEGIN
    current_info."captionReview":=coalesce(prior."captionReview",current_info."captionReview");
    RETURN current_info;
END $$;

CREATE FUNCTION mymedia.receipt_extras(s mymedia.probe_supplement)
RETURNS mymedia.extension_field[] LANGUAGE sql IMMUTABLE AS $$
    SELECT ARRAY(SELECT ROW(path[2:],kind,string_value,number_value,boolean_value)::mymedia.extension_field
        FROM unnest(s._extensions) WHERE path[1]='generatedSubtitle' AND cardinality(path)>1)
$$;

CREATE FUNCTION mymedia.record_subtitle(s mymedia.probe_supplement, receipt mymedia.subtitle_receipt,
    rejected mymedia.subtitle_rejection[]) RETURNS mymedia.probe_supplement LANGUAGE plpgsql IMMUTABLE AS $$
BEGIN
    s."generatedSubtitle":=receipt;
    s._extensions:=ARRAY(SELECT e FROM unnest(s._extensions) e WHERE path[1]<>'generatedSubtitle');
    IF rejected IS NOT NULL THEN
        s._extensions:=s._extensions || ARRAY[ROW(ARRAY['generatedSubtitle','rejectedSources'],'object',NULL,NULL,NULL)::mymedia.extension_field]
          || ARRAY(SELECT ROW(ARRAY['generatedSubtitle','rejectedSources',source],'string',reason,NULL,NULL)::mymedia.extension_field
              FROM unnest(rejected));
    END IF;
    RETURN s;
END $$;

CREATE FUNCTION mymedia.rescan_supplement(s mymedia.probe_supplement,prior mymedia.probe_supplement)
RETURNS mymedia.probe_supplement LANGUAGE plpgsql IMMUTABLE AS $$
BEGIN
    IF prior."generatedSubtitle" IS DISTINCT FROM NULL THEN
        s."generatedSubtitle":=prior."generatedSubtitle";
        s._extensions:=s._extensions || ARRAY(SELECT e FROM unnest(prior._extensions) e WHERE path[1]='generatedSubtitle');
    END IF;
    RETURN s;
END $$;

-- A subtitle publication can change the revision while a provider is running.
-- Compare all non-probe attributes, including children, before accepting that race.
CREATE FUNCTION mymedia.refresh_guard(c mymedia.catalog_item) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT encode(sha256(record_send(ROW(c.id,c.library_id,c.root,c.path,c.fingerprint,c.series,c.season,c.episode,c.year,c.technical,c.problem,c.provider,c.external_id,c.metadata_extra,c.locked,c.missing_since,c.held,c.removed,c.refresh_at,c.claim,c.claimed_until,c.force_refresh,c.note,c.thumbnail,c.added_at,c.changed_at,c.manual_cut,c.refresh_failures,c.refreshed_at,c.refresh_priority,c.refresh_hold,c.meta_tags,c.meta_companies,c.meta_distributors,c.meta_voices,c.meta_directors,c.meta_classification,c.meta_runtime,c.meta_duration,c.meta_resolution,c.meta_episode_count,c.meta_season_count,c.meta_title,c.meta_original,c.meta_summary,c.meta_date,c.meta_filming_date,c.meta_episode_title,c.meta_episode_summary,c.meta_season_title,c.meta_still,c.meta_poster,c.meta_season_poster,c.meta_backdrop,c.meta_landscape,c.meta_logo,c.meta_gallery,c.meta_genres,c.meta_characters,c.meta_country,c.meta_language,c.meta_status,c.meta_movie_series,c.meta_media_type,c.meta_group_id,c.meta_bangumi_id,c.meta_tmdb_hint,c.meta_set_movie,c.meta_set_id,c.meta_episode_fallback,c.meta_release_name,c.meta_source_aliases,c.meta_aliases,c.meta_rating,c.meta_votes,c.meta_summary_source,c.meta_episode_summary_source,c.meta_cast,c.meta_voice_actors,c.meta_actresses,c.meta_actors,c.meta_other_cast,c.meta_director,c.meta_writer,c.meta_studio,c.meta_tagline,c.meta_automatic,c.meta_verified_title,c.meta_verified_original,c.meta_inferred_chapter,c.episode_air_date,mymedia.field_rows(c)))),'hex')
$$;

-- Retire the document projections and their assignment casts. Keep the
-- scalar catalog view updatable for administrative queries.
ALTER TABLE mymedia.library ALTER COLUMN rules SET DEFAULT
    ROW(NULL,NULL,NULL,NULL,NULL,NULL,NULL,true)::mymedia.scan_rules;
DROP CAST (jsonb AS mymedia.extension_field[]);
DROP CAST (jsonb AS mymedia.probe_supplement);
DROP VIEW mymedia.metadata_quality, mymedia.metadata_checks, mymedia.review_file, mymedia.skip_marks;
CREATE FUNCTION mymedia.mapped_targets(bid integer) RETURNS mymedia.tmdb_target[]
LANGUAGE sql STABLE STRICT AS $$
    SELECT array_agg(target ORDER BY position) FROM mymedia.episode_target WHERE bangumi_episode=bid
$$;

CREATE OR REPLACE VIEW mymedia.catalog_card_source AS
SELECT id,library_id,series,year,season,episode,provider,external_id,
       coalesce(nullif(series,''),path) AS name,
       coalesce(nullif(meta_title,''),nullif(series,''),'') AS title,
       substring(path from '(?i)\[tmdbid=([0-9]+)\]') AS tag,
       coalesce(library_id::text||'/tmdb-'||substring(path from '(?i)\[tmdbid=([0-9]+)\]'),
                mymedia.work_key(library_id,series,year,id)) AS identity,
       mymedia.catalog_subject(provider,external_id,meta_bangumi_id) AS subject,
       coalesce(meta_group_id,'') AS mapping,
       thumbnail,root,missing_since,held,problem<>'' AS broken,
       claim IS NOT NULL AS active,refresh_at
FROM mymedia.catalog_item WHERE NOT removed;

CREATE OR REPLACE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce((mapped.t).season::text,season) season,coalesce((mapped.t).episode::text,episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified,e.single_target) t FROM mymedia.anime_identification i LEFT JOIN mymedia.episode_mapping e USING(bangumi_episode)
        JOIN mymedia.catalog_item c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND (i.verified).tmdb_id::text=card.external_id) OR (e.single_target IS DISTINCT FROM NULL
        AND (e.single_target).kind='tv' AND (e.single_target).tmdb_id::text=card.external_id AND (i.verified IS NULL OR i.verified=e.single_target))) AND coalesce(card.tag,c.meta_tmdb_hint,card.external_id)=card.external_id AND c.episode_air_date=i.air
      ) mapped ON true;

CREATE VIEW mymedia.metadata_checks AS
WITH items AS (
 SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,
 c.episode_air_date::text air,c.meta_episode_title title,c.meta_episode_summary summary,
 c.meta_still still,i.bangumi_episode,i.air::text expected,e.single_target,i.verified,c.note,
 coalesce(CASE WHEN c.provider='tmdb' THEN nullif(c.external_id,'') END,c.meta_tmdb_hint,substring(c.path from '(?i)\[tmdbid=([0-9]+)\]')) tag,c.library_id
 FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.episode_mapping e ON e.bangumi_episode=i.bangumi_episode
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('anime','tv','series') AND c.episode<>'' AND c.season<>''
), checked AS (
 SELECT id,series,season,episode,revision,bangumi_episode,mymedia.mapped_targets(bangumi_episode) targets,concat_ws('、',
 CASE WHEN (note LIKE '%映射%' OR note='已采集，分集资料待自动复查') OR bangumi_episode IS NOT NULL AND ((verified IS DISTINCT FROM NULL AND single_target IS DISTINCT FROM verified) OR (single_target).kind IS DISTINCT FROM 'tv' OR (single_target).tmdb_id::text IS DISTINCT FROM tag) THEN '映射冲突' END,
 CASE WHEN expected IS NOT NULL AND expected IS DISTINCT FROM air THEN '日期不符' END,
 CASE WHEN coalesce(air,'')='' THEN '缺播出日期' END,
 CASE WHEN coalesce(title,'')='' THEN '缺标题' END,
 CASE WHEN coalesce(summary,'')='' THEN '缺简介' END,
 CASE WHEN coalesce(still,'')='' THEN '缺剧照' END,
 CASE WHEN language LIKE 'zh%' AND (concat(title,summary) ~ '[ぁ-ゖ가-힣]' OR concat(title,summary) ~ '[ァ-ヺｦ-ﾟ]{4}') THEN '非中文' END,
 CASE WHEN title<>'' AND air<>'' AND min(season) OVER w<>max(season) OVER w THEN '跨季重复' END) issues
 FROM items WINDOW w AS (PARTITION BY library_id,series,provider,external_id,air,title)
)
SELECT * FROM checked WHERE issues<>'';

CREATE VIEW mymedia.metadata_quality AS
WITH classified AS (
 SELECT q.id,q.series,q.season,q.episode,q.revision,q.bangumi_episode,q.targets,
   CASE WHEN c.meta_episode_fallback IN ('zh','ja') AND l.kind='anime' AND l.language LIKE 'zh%'
        THEN array_to_string(array_remove(string_to_array(q.issues,'、'),'非中文'),'、')
        ELSE q.issues END AS issues
 FROM mymedia.metadata_checks q JOIN mymedia.catalog_item c ON c.id=q.id
 JOIN mymedia.library l ON l.id=c.library_id
)
SELECT * FROM classified WHERE issues<>'';

CREATE VIEW mymedia.review_file AS
 SELECT c.id,c.library_id,c.root,c.path,c.fingerprint,c.series,c.year,c.season,c.episode,c.problem,
 c.revision,d.digest,d.links,
 split_part(c.fingerprint,':',1)||':'||split_part(c.fingerprint,':',2) AS inode,
 split_part(c.fingerprint,':',3) AS bytes,c.probe,c.probe_extra
 FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.file_digest d ON d.item_id=c.id AND d.fingerprint=c.fingerprint
 WHERE NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND NOT l.retired
 AND l.kind IN ('movie','series','anime','documentary') AND c.root=ANY(l.roots)
 AND split_part(c.fingerprint,':',3) ~ '^[1-9][0-9]*$';


DROP FUNCTION mymedia.subtitle_identity(mymedia.library,mymedia.catalog);
DROP VIEW mymedia.catalog;
CREATE VIEW mymedia.catalog AS SELECT c.*,mymedia.field_rows(c) fields FROM mymedia.catalog_item c;

DROP FUNCTION
    mymedia.add_shows,
    mymedia.candidates,
    mymedia.collection_edits,
    mymedia.collection_rows,
    mymedia.complete_episode,
    mymedia.content_json,
    mymedia.content_rows,
    mymedia.episode_targets,
    mymedia.extensions,
    mymedia.file_details,
    mymedia.file_json,
    mymedia.findings,
    mymedia.guide_rows,
    mymedia.incoming,
    mymedia.metadata_json,
    mymedia.plan_files,
    mymedia.probe_json,
    mymedia.probe_supplement,
    mymedia.regions,
    mymedia.rejection_map,
    mymedia.rejections,
    mymedia.remember_work,
    mymedia.replace_edits,
    mymedia.request_targets,
    mymedia.restore,
    mymedia.save_collection,
    mymedia.save_guide,
    mymedia.save_marks,
    mymedia.save_matches,
    mymedia.save_relations,
    mymedia.scan_details,
    mymedia.scan_options,
    mymedia.segment_rows,
    mymedia.snapshot,
    mymedia.string_list,
    mymedia.subject_id,
    mymedia.target,
    mymedia.target_json,
    mymedia.track_json,
    mymedia.track_rows,
    mymedia.unpack_probe,
    mymedia.wire,
    mymedia.wire_list,
    mymedia.work_names;

-- upgrade to 35
-- A segment comparison stores the identities and versions of the two
-- adjacent episodes as ordinary columns. Leave claims and results intact.
ALTER TABLE mymedia.segment_analysis
    ADD COLUMN previous_id uuid,
    ADD COLUMN previous_version text,
    ADD COLUMN next_id uuid,
    ADD COLUMN next_version text;

UPDATE mymedia.segment_analysis
SET previous_id = (neighbors).previous_id,
    previous_version = (neighbors).previous_version,
    next_id = (neighbors).next_id,
    next_version = (neighbors).next_version
WHERE neighbors IS DISTINCT FROM NULL;

ALTER TABLE mymedia.segment_analysis DROP COLUMN neighbors;
DROP TYPE mymedia.segment_neighbors;

-- Retire input-only types once their callers bind ordinary columns.
DROP FUNCTION mymedia.store_edits(uuid, mymedia.collection_change[]);
DROP TYPE mymedia.collection_change;
DROP TYPE mymedia.gap_filter;
DROP TYPE mymedia.missing_work;
DROP TYPE mymedia.harvest_filter;
DROP TYPE mymedia.harvest_completion;
DROP TYPE mymedia.maintenance_input;
DROP TYPE mymedia.plan_entry;

-- upgrade to 36
-- Batch writes now use individual bind parameters. Nothing persists these inputs.
DROP FUNCTION mymedia.store_marks, mymedia.store_shows, mymedia.store_relations,
    mymedia.store_guide, mymedia.store_collection, mymedia.store_matches, mymedia.scan_inventory;
DROP TYPE mymedia.mark_change, mymedia.mark_input, mymedia.show_input, mymedia.broadcast_input,
    mymedia.collection_input, mymedia.relation_input, mymedia.guide_input, mymedia.sidecar_entry,
    mymedia.subtitle_input, mymedia.segment_input, mymedia.imdb_input, mymedia.sample_peer,
    mymedia.subject_input, mymedia.episode_input, mymedia.identification_input, mymedia.scan_input,
    mymedia.content_value, mymedia.text_pair;

-- Findings and samples retain their original order. A job with no findings
-- or a failed sample still has a parent row.
CREATE TABLE mymedia.deep_finding (
    item_id uuid REFERENCES mymedia.deep_check(item_id) ON DELETE CASCADE,
    position integer CHECK(position>0),
    kind text, at_seconds float8, offset_ms bigint, byte_offset bigint,
    PRIMARY KEY(item_id,position)
);
INSERT INTO mymedia.deep_finding
SELECT item_id,n,(findings[n]).kind,(findings[n]).at,(findings[n])."offsetMs",(findings[n])."byteOffset"
FROM mymedia.deep_check CROSS JOIN LATERAL generate_subscripts(findings,1) n;
DROP TRIGGER deep_notice ON mymedia.deep_check;
ALTER TABLE mymedia.deep_check ADD COLUMN finding_count integer NOT NULL DEFAULT 0;
UPDATE mymedia.deep_check SET finding_count=cardinality(findings) WHERE cardinality(findings)>0;
ALTER TABLE mymedia.deep_check DROP COLUMN findings;
CREATE TRIGGER deep_notice AFTER UPDATE OF status ON mymedia.deep_check FOR EACH ROW
WHEN (OLD.status<>NEW.status AND (NEW.status='failed' OR (NEW.status='done' AND NEW.finding_count>0)))
EXECUTE FUNCTION mymedia.queue_notice();
CREATE OR REPLACE FUNCTION mymedia.capture_background_event() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
  label text := NEW.status;
  issue boolean := NEW.status='failed';
BEGIN
  IF TG_OP='UPDATE' AND OLD.status=NEW.status THEN
    IF TG_TABLE_NAME<>'subtitle_job' THEN RETURN NULL; END IF;
    IF (NEW.stage,NEW.detail) IS NOT DISTINCT FROM (OLD.stage,OLD.detail) THEN RETURN NULL; END IF;
  END IF;
  IF TG_TABLE_NAME='subtitle_job' THEN
    label := concat_ws(' ',label,nullif(NEW.stage,''),nullif(NEW.detail,''));
  ELSIF TG_TABLE_NAME='deep_check' AND NEW.status='done' THEN
    issue := NEW.finding_count>0;
    label := label||' '||NEW.finding_count||' 项异常';
  END IF;
  INSERT INTO mymedia.event_log(category,subject,message,warning)
    VALUES(TG_ARGV[0],NEW.item_id,left(label,2048),issue);
  RETURN NULL;
END $$;

DROP TYPE mymedia.finding;

CREATE TABLE mymedia.sample_slice (
    item_id uuid REFERENCES mymedia.media_sample(item_id) ON DELETE CASCADE,
    position integer CHECK(position>0),
    video numeric[], audio numeric[], extra mymedia.extension_field[] DEFAULT '{}',
    PRIMARY KEY(item_id,position)
);
INSERT INTO mymedia.sample_slice
SELECT item_id,n,(signature[n]).video,(signature[n]).audio,(signature[n])._extensions
FROM mymedia.media_sample CROSS JOIN LATERAL generate_subscripts(signature,1) n;
ALTER TABLE mymedia.media_sample DROP COLUMN signature;
DROP TYPE mymedia.sample_region;

CREATE FUNCTION mymedia.clear_findings() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.deep_finding WHERE item_id=NEW.item_id;
    RETURN NULL;
END $$;
CREATE TRIGGER clear_findings AFTER UPDATE OF status ON mymedia.deep_check
FOR EACH ROW WHEN (NEW.status IN ('queued','done','failed')) EXECUTE FUNCTION mymedia.clear_findings();

-- Mapping targets have ordinary keys and columns. Position distinguishes
-- repeated provider matches and makes ambiguous targets visible.
DROP VIEW mymedia.metadata_quality, mymedia.metadata_checks, mymedia.anime_quarters;
DROP FUNCTION mymedia.mapped_targets;
ALTER TABLE mymedia.subject_target
    ADD COLUMN kind text, ADD COLUMN tmdb_id integer,
    ADD COLUMN season integer, ADD COLUMN episode integer,
    ADD COLUMN extra mymedia.extension_field[] DEFAULT '{}';
UPDATE mymedia.subject_target SET kind=(target).kind, tmdb_id=(target).tmdb_id,
    season=(target).season, episode=(target).episode, extra=(target).extra;
ALTER TABLE mymedia.episode_target
    ADD COLUMN kind text, ADD COLUMN tmdb_id integer,
    ADD COLUMN season integer, ADD COLUMN episode integer,
    ADD COLUMN extra mymedia.extension_field[] DEFAULT '{}';
UPDATE mymedia.episode_target SET kind=(target).kind, tmdb_id=(target).tmdb_id,
    season=(target).season, episode=(target).episode, extra=(target).extra;
ALTER TABLE mymedia.anime_identification
    ADD COLUMN verified_kind text, ADD COLUMN verified_tmdb_id integer,
    ADD COLUMN verified_season integer, ADD COLUMN verified_episode integer,
    ADD COLUMN verified_extra mymedia.extension_field[] DEFAULT '{}';
UPDATE mymedia.anime_identification SET verified_kind=(verified).kind, verified_tmdb_id=(verified).tmdb_id,
    verified_season=(verified).season, verified_episode=(verified).episode, verified_extra=(verified).extra;
CREATE OR REPLACE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,season,episode,tag,provider,external_id,mapping,held,missing_since,broken FROM mymedia.catalog_card;
DROP VIEW mymedia.subject_mapping;
ALTER TABLE mymedia.subject_target DROP COLUMN target;
CREATE VIEW mymedia.subject_mapping AS
SELECT a.bangumi, t.kind AS target_kind,t.tmdb_id,t.season AS target_season,t.episode AS target_episode
FROM mymedia.anime_subject a
LEFT JOIN mymedia.subject_target t ON a.bangumi=t.bangumi AND t.position=1
AND NOT EXISTS(SELECT FROM mymedia.subject_target b WHERE b.bangumi=a.bangumi AND b.position=2);
DROP VIEW mymedia.episode_mapping;
ALTER TABLE mymedia.episode_target DROP COLUMN target;
CREATE VIEW mymedia.episode_mapping AS
SELECT a.bangumi_episode, a.bangumi,t.kind AS target_kind,t.tmdb_id,t.season AS target_season,t.episode AS target_episode
FROM mymedia.anime_episode a
LEFT JOIN mymedia.episode_target t ON a.bangumi_episode=t.bangumi_episode AND t.position=1
AND NOT EXISTS(SELECT FROM mymedia.episode_target b WHERE b.bangumi_episode=a.bangumi_episode AND b.position=2);
CREATE OR REPLACE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce(mapped.mapped_season::text,season) season,coalesce(mapped.mapped_episode::text,episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified_season,e.target_season) mapped_season,coalesce(i.verified_episode,e.target_episode) mapped_episode FROM mymedia.anime_identification i LEFT JOIN mymedia.episode_mapping e USING(bangumi_episode)
        JOIN mymedia.catalog_item c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND i.verified_tmdb_id::text=card.external_id) OR (e.tmdb_id IS NOT NULL
        AND e.target_kind='tv' AND e.tmdb_id::text=card.external_id AND (i.verified_tmdb_id IS NULL OR (i.verified_kind IS NOT DISTINCT FROM e.target_kind AND i.verified_tmdb_id IS NOT DISTINCT FROM e.tmdb_id AND i.verified_season IS NOT DISTINCT FROM e.target_season AND i.verified_episode IS NOT DISTINCT FROM e.target_episode)))) AND coalesce(card.tag,c.meta_tmdb_hint,card.external_id)=card.external_id AND c.episode_air_date=i.air
      ) mapped ON true;

CREATE VIEW mymedia.metadata_checks AS
WITH items AS (
 SELECT c.id,c.series,c.season,c.episode,c.revision,c.provider,c.external_id,l.language,
 c.episode_air_date::text air,c.meta_episode_title title,c.meta_episode_summary summary,
 c.meta_still still,i.bangumi_episode,i.air::text expected,e.target_kind,e.tmdb_id,e.target_season,e.target_episode,i.verified_tmdb_id,i.verified_kind,i.verified_season,i.verified_episode,c.note,
 coalesce(CASE WHEN c.provider='tmdb' THEN nullif(c.external_id,'') END,c.meta_tmdb_hint,substring(c.path from '(?i)\[tmdbid=([0-9]+)\]')) tag,c.library_id
 FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
 LEFT JOIN mymedia.anime_identification i ON i.item_id=c.id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.episode_mapping e ON e.bangumi_episode=i.bangumi_episode
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('anime','tv','series') AND c.episode<>'' AND c.season<>''
), checked AS (
 SELECT id,series,season,episode,revision,bangumi_episode,concat_ws('、',
 CASE WHEN (note LIKE '%映射%' OR note='已采集，分集资料待自动复查') OR bangumi_episode IS NOT NULL AND ((verified_tmdb_id IS NOT NULL AND NOT (verified_kind IS NOT DISTINCT FROM target_kind AND verified_tmdb_id IS NOT DISTINCT FROM tmdb_id AND verified_season IS NOT DISTINCT FROM target_season AND verified_episode IS NOT DISTINCT FROM target_episode)) OR target_kind IS DISTINCT FROM 'tv' OR tmdb_id::text IS DISTINCT FROM tag) THEN '映射冲突' END,
 CASE WHEN expected IS NOT NULL AND expected IS DISTINCT FROM air THEN '日期不符' END,
 CASE WHEN coalesce(air,'')='' THEN '缺播出日期' END,
 CASE WHEN coalesce(title,'')='' THEN '缺标题' END,
 CASE WHEN coalesce(summary,'')='' THEN '缺简介' END,
 CASE WHEN coalesce(still,'')='' THEN '缺剧照' END,
 CASE WHEN language LIKE 'zh%' AND (concat(title,summary) ~ '[ぁ-ゖ가-힣]' OR concat(title,summary) ~ '[ァ-ヺｦ-ﾟ]{4}') THEN '非中文' END,
 CASE WHEN title<>'' AND air<>'' AND min(season) OVER w<>max(season) OVER w THEN '跨季重复' END) issues
 FROM items WINDOW w AS (PARTITION BY library_id,series,provider,external_id,air,title)
)
SELECT * FROM checked WHERE issues<>'';

CREATE VIEW mymedia.metadata_quality AS
WITH classified AS (
 SELECT q.id,q.series,q.season,q.episode,q.revision,q.bangumi_episode,
   CASE WHEN c.meta_episode_fallback IN ('zh','ja') AND l.kind='anime' AND l.language LIKE 'zh%'
        THEN array_to_string(array_remove(string_to_array(q.issues,'、'),'非中文'),'、')
        ELSE q.issues END AS issues
 FROM mymedia.metadata_checks q JOIN mymedia.catalog_item c ON c.id=q.id
 JOIN mymedia.library l ON l.id=c.library_id
)
SELECT * FROM classified WHERE issues<>'';


ALTER TABLE mymedia.anime_identification DROP COLUMN verified,
    ADD CONSTRAINT has_identity CHECK(bangumi_episode IS NOT NULL OR verified_tmdb_id IS NOT NULL);
CREATE INDEX episode_reverse ON mymedia.episode_target(tmdb_id,season,episode) WHERE position=1 AND kind='tv';
DROP TYPE mymedia.tmdb_target;
CREATE VIEW mymedia.anime_quarters AS
SELECT a.*,date_trunc('quarter',a.premiere::timestamp)::date AS quarter_start,
 (SELECT count(*)::int FROM mymedia.anime_broadcast b WHERE b.subject=a.subject) listed,
 m.target_kind,m.tmdb_id,m.target_season,m.target_episode
FROM mymedia.anime_catalog a LEFT JOIN mymedia.subject_mapping m ON m.bangumi=a.subject
WHERE a.premiere IS NOT NULL;

DROP TRIGGER wake_watcher ON mymedia.library;
ALTER TABLE mymedia.library
    ADD COLUMN rule_folders text, ADD COLUMN rule_extensions_list text,
    ADD COLUMN rule_globs text, ADD COLUMN rule_patterns text,
    ADD COLUMN rule_min_kib bigint, ADD COLUMN rule_min_seconds bigint,
    ADD COLUMN refresh_days integer, ADD COLUMN watch boolean DEFAULT true;
UPDATE mymedia.library SET rule_folders=(rules).folders,rule_extensions_list=(rules).extensions,
    rule_globs=(rules).globs,rule_patterns=(rules).patterns,
    rule_min_kib=(rules)."minKib",rule_min_seconds=(rules)."minSeconds",
    refresh_days=(rules)."refreshDays",watch=coalesce((rules).watch,true);
ALTER TABLE mymedia.library DROP COLUMN rules;
DROP TYPE mymedia.scan_rules;
CREATE TRIGGER wake_watcher AFTER INSERT OR DELETE OR UPDATE OF roots, watch, retired ON mymedia.library
FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();
-- Turn the generated projections into ordinary columns before removing their source.
ALTER TABLE mymedia.file_plan
    ALTER action DROP EXPRESSION, ALTER plan_roots DROP EXPRESSION,
    ALTER plan_scope DROP EXPRESSION, ALTER target_root DROP EXPRESSION,
    ADD COLUMN intent_action text, ADD COLUMN track_number numeric,
    ADD COLUMN delete_subscriptions boolean, ADD COLUMN required_roots text[],
    ADD COLUMN intent_extra mymedia.extension_field[], ADD COLUMN manifest_extra mymedia.extension_field[];
UPDATE mymedia.file_plan p SET intent_action=(intent).action,track_number=(intent).track,
    delete_subscriptions=(intent)."deleteSubscriptions",intent_extra=(intent)._extensions,
    manifest_extra=(manifest)._extensions,required_roots=ARRAY(
        SELECT p.plan_roots[n] FROM generate_subscripts(p.plan_roots,1) n
        WHERE EXISTS(SELECT FROM mymedia.plan_path f WHERE f.plan_id=p.id AND
            (starts_with(f.path,rtrim(p.plan_roots[n],'/')||'/') OR starts_with(f.target,rtrim(p.plan_roots[n],'/')||'/'))));
ALTER TABLE mymedia.file_plan ALTER required_roots SET NOT NULL;
CREATE TABLE mymedia.plan_selection (
    plan_id uuid REFERENCES mymedia.file_plan(id) ON DELETE CASCADE,
    position integer CHECK(position>0), item_id uuid, revision bigint, PRIMARY KEY(plan_id,position)
);
INSERT INTO mymedia.plan_selection
SELECT id,n,((intent).items[n]).id,((intent).items[n]).revision
FROM mymedia.file_plan CROSS JOIN LATERAL generate_subscripts((intent).items,1) n;
CREATE TABLE mymedia.plan_subscription_item (
    plan_id uuid REFERENCES mymedia.file_plan(id) ON DELETE CASCADE,
    position integer CHECK(position>0), key text,label text,kind text,title text,ref text,bgm text,year text,season numeric,
    PRIMARY KEY(plan_id,position)
);
INSERT INTO mymedia.plan_subscription_item
SELECT id,n,(sub).key,(sub).label,((sub).identity).kind,((sub).identity).title,
    ((sub).identity).ref,((sub).identity).bgm,((sub).identity).year,((sub).identity).season
FROM (SELECT id,n,(manifest).subscriptions[n] sub FROM mymedia.file_plan
      CROSS JOIN LATERAL generate_subscripts((manifest).subscriptions,1) n) saved;
ALTER TABLE mymedia.file_plan DROP intent, DROP manifest;
DROP TYPE mymedia.file_intent, mymedia.file_selection, mymedia.plan_header,
    mymedia.plan_subscription, mymedia.subscription_identity;

ALTER TABLE mymedia.plan_receipt
    ADD COLUMN item uuid, ADD COLUMN stamp text, ADD COLUMN bytes numeric,
    ADD COLUMN allocated numeric, ADD COLUMN links numeric, ADD COLUMN destination_path text,
    ADD COLUMN destination_device numeric, ADD COLUMN destination_inode numeric,
    ADD COLUMN track_video text, ADD COLUMN track_stamp text, ADD COLUMN stream text,
    ADD COLUMN format text, ADD COLUMN convert_text boolean, ADD COLUMN extra mymedia.extension_field[];
UPDATE mymedia.plan_receipt SET item=(details).item,stamp=(details).stamp,bytes=(details).bytes,
    allocated=(details).allocated,links=(details).links,extra=(details)._extensions,
    destination_path=((details).destination_dir).path,destination_device=((details).destination_dir).device,
    destination_inode=((details).destination_dir).inode,track_video=((details).track).video,
    track_stamp=((details).track).stamp,stream=((details).track).stream,
    format=((details).track).format,convert_text=((details).track).convert_text;
ALTER TABLE mymedia.plan_receipt DROP details;

ALTER TABLE mymedia.plan_path
    ADD COLUMN item uuid, ADD COLUMN stamp text, ADD COLUMN bytes numeric,
    ADD COLUMN allocated numeric, ADD COLUMN links numeric, ADD COLUMN destination_path text,
    ADD COLUMN destination_device numeric, ADD COLUMN destination_inode numeric,
    ADD COLUMN track_video text, ADD COLUMN track_stamp text, ADD COLUMN stream text,
    ADD COLUMN format text, ADD COLUMN convert_text boolean, ADD COLUMN extra mymedia.extension_field[];
UPDATE mymedia.plan_path SET item=(details).item,stamp=(details).stamp,bytes=(details).bytes,
    allocated=(details).allocated,links=(details).links,extra=(details)._extensions,
    destination_path=((details).destination_dir).path,destination_device=((details).destination_dir).device,
    destination_inode=((details).destination_dir).inode,track_video=((details).track).video,
    track_stamp=((details).track).stamp,stream=((details).track).stream,
    format=((details).track).format,convert_text=((details).track).convert_text;
ALTER TABLE mymedia.plan_path DROP details;
DROP TYPE mymedia.file_details, mymedia.destination, mymedia.extraction_track;

-- A selection refers to the original item and revision, even after deletion.
CREATE TABLE mymedia.harvest_selection (
    job_id uuid REFERENCES mymedia.harvest ON DELETE CASCADE,
    position integer CHECK(position>0), item_id uuid, revision text,
    PRIMARY KEY(job_id,position)
);
INSERT INTO mymedia.harvest_selection
SELECT id,n,((request).targets[n]).id,((request).targets[n]).revision
FROM mymedia.harvest CROSS JOIN LATERAL generate_subscripts((request).targets,1) n;
ALTER TABLE mymedia.harvest
    ALTER COLUMN search_query DROP EXPRESSION,
    ALTER COLUMN media_kind DROP EXPRESSION,
    ALTER COLUMN release_year DROP EXPRESSION,
    ALTER COLUMN confirmed DROP EXPRESSION,
    ALTER COLUMN source_files DROP EXPRESSION,
    ADD COLUMN request_provider text,
    ADD COLUMN external text,
    ADD COLUMN request_languages text[],
    ADD COLUMN ai boolean,
    ADD COLUMN has_export boolean,
    ADD COLUMN export_metadata boolean,
    ADD COLUMN export_raw boolean,
    ADD COLUMN export_nfo boolean,
    ADD COLUMN export_poster boolean,
    ADD COLUMN export_backdrop boolean,
    ADD COLUMN export_stills boolean,
    ADD COLUMN export_portraits text[],
    ADD COLUMN export_synopsis boolean,
    ADD COLUMN export_ratings boolean,
    ADD COLUMN export_credits boolean,
    ADD COLUMN export_episodes boolean,
    ADD COLUMN export_prefix text,
    ADD COLUMN export_directory text,
    ADD COLUMN request_extra mymedia.extension_field[];
UPDATE mymedia.harvest SET
    request_provider=(request).provider,
    external=(request).external,
    request_languages=(request).languages,
    ai=(request).ai,
    has_export=(request).export IS DISTINCT FROM NULL,
    export_metadata=(request).export.metadata,
    export_raw=(request).export.raw,
    export_nfo=(request).export.nfo,
    export_poster=(request).export.poster,
    export_backdrop=(request).export.backdrop,
    export_stills=(request).export.stills,
    export_portraits=(request).export.portraits,
    export_synopsis=(request).export.synopsis,
    export_ratings=(request).export.ratings,
    export_credits=(request).export.credits,
    export_episodes=(request).export.episodes,
    export_prefix=(request).export.prefix,
    export_directory=(request).export.directory,
    request_extra=(request)._extensions;
ALTER TABLE mymedia.harvest DROP COLUMN target_ids, DROP COLUMN request;
DROP FUNCTION mymedia.target_ids, mymedia.confirm_request;
DROP TYPE mymedia.harvest_request, mymedia.harvest_target, mymedia.export_options;

DROP FUNCTION mymedia.prior_work;
ALTER TABLE mymedia.catalog_track ADD COLUMN profile_provided boolean NOT NULL DEFAULT false;
UPDATE mymedia.catalog_track t SET profile_provided=true WHERE profile IS NOT NULL OR EXISTS (
    SELECT FROM generate_subscripts(t.extra,1) n WHERE (t.extra[n]).path=ARRAY['profile']
);

-- The application writes scalar attributes and their child rows in one transaction.
DROP VIEW mymedia.catalog;
DROP TRIGGER unpack_metadata ON mymedia.catalog_item;
DROP TRIGGER metadata_time ON mymedia.catalog_item;
DROP TRIGGER sync_catalog_card ON mymedia.catalog_item;
DROP FUNCTION mymedia.unpack_metadata, mymedia.metadata_time, mymedia.refresh_guard, mymedia.field_rows;
CREATE TABLE mymedia.catalog_property (
    item_id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,ordinal),
    FOREIGN KEY(item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.catalog_property
SELECT p.id,n,(p.metadata_extra[n]).path,(p.metadata_extra[n]).kind,(p.metadata_extra[n]).string_value,
       (p.metadata_extra[n]).number_value,(p.metadata_extra[n]).boolean_value
FROM mymedia.catalog_item p CROSS JOIN LATERAL generate_subscripts(p.metadata_extra,1) n;
ALTER TABLE mymedia.catalog_item DROP COLUMN metadata_extra;
CREATE TABLE mymedia.credit_property (
    item_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,position,ordinal),
    FOREIGN KEY(item_id,position) REFERENCES mymedia.catalog_credit(item_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.credit_property
SELECT p.item_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.catalog_credit p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.catalog_credit DROP COLUMN extra;

CREATE TRIGGER sync_catalog_card AFTER INSERT OR DELETE OR UPDATE OF library_id, series, year, season, episode, provider, external_id,
    meta_title, meta_bangumi_id, meta_group_id, path, thumbnail, root, missing_since, held, problem, claim, refresh_at, removed
    ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.sync_catalog_card();

CREATE FUNCTION mymedia.search_terms(item uuid) RETURNS text LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT concat_ws(' ',
        c.meta_title,c.meta_original,c.meta_summary,c.meta_date,c.meta_filming_date,c.meta_episode_title,
        c.meta_episode_summary,c.meta_season_title,c.meta_still,c.meta_poster,c.meta_season_poster,c.meta_backdrop,
        c.meta_landscape,c.meta_logo,c.meta_gallery,c.meta_genres,c.meta_characters,c.meta_country,
        c.meta_language,c.meta_status,c.meta_movie_series,c.meta_media_type,c.meta_group_id,c.meta_bangumi_id,
        c.meta_tmdb_hint,c.meta_set_movie,c.meta_set_id,c.meta_episode_fallback,c.meta_release_name,c.meta_source_aliases,
        c.meta_aliases,c.meta_rating,c.meta_votes,c.meta_summary_source,c.meta_episode_summary_source,c.meta_cast,
        c.meta_voice_actors,c.meta_actresses,c.meta_actors,c.meta_other_cast,c.meta_tags,c.meta_companies,
        c.meta_distributors,c.meta_voices,c.meta_directors,c.meta_classification,c.meta_runtime,c.meta_duration,
        c.meta_resolution,c.meta_episode_count,c.meta_season_count,c.meta_director,c.meta_writer,c.meta_studio,
        c.meta_tagline,c.episode_air_date,c.meta_automatic,c.meta_verified_title,c.meta_verified_original,c.meta_inferred_chapter,
        (SELECT string_agg(concat_ws(' ',person_id,name,role,character_name),' ') FROM mymedia.catalog_credit WHERE item_id=c.id),
        (SELECT string_agg(external_id,' ') FROM mymedia.catalog_identifier WHERE item_id=c.id),
        (SELECT string_agg(concat_ws(' ',score,votes),' ') FROM mymedia.catalog_rating WHERE item_id=c.id),
        (SELECT string_agg(concat_ws(' ',source_text,translated,target_language),' ') FROM mymedia.catalog_translation WHERE item_id=c.id),
        (SELECT string_agg(coalesce(string_value,number_value::text),' ') FROM mymedia.catalog_property WHERE item_id=c.id),
        (SELECT string_agg(string_value,' ') FROM mymedia.credit_property WHERE item_id=c.id))
    FROM mymedia.catalog_item c WHERE c.id=item
$$;

-- upgrade to 37
-- Policy now comes from the linked metadata and subtitle libraries.
-- Remove the former decision functions after replacing their callers.
DROP FUNCTION mymedia.subtitle_timing(text,boolean,boolean,boolean,mymedia.probe,text);
DROP FUNCTION mymedia.subtitle_needed(mymedia.probe,text,boolean,boolean,boolean);
DROP FUNCTION mymedia.subtitle_chinese(text);

-- upgrade to 38
-- Keep decoder facts on the file, with one row per track, marker or rejection.
DROP VIEW mymedia.review_file;
DROP FUNCTION mymedia.rescan_probe, mymedia.merge_probe, mymedia.rescan_supplement, mymedia.receipt_extras,
    mymedia.record_subtitle, mymedia.tracks;
ALTER TABLE mymedia.catalog_item
    ALTER COLUMN generated_subtitle_digest DROP EXPRESSION,
    ADD COLUMN probe_present boolean NOT NULL DEFAULT false,
    ADD COLUMN receipt_tag text, ADD COLUMN receipt_timing text,
    ADD COLUMN has_segments boolean NOT NULL DEFAULT false,
    ADD COLUMN probe_video text,
    ADD COLUMN probe_resolution text,
    ADD COLUMN probe_container text,
    ADD COLUMN probe_range text,
    ADD COLUMN probe_hdr text,
    ADD COLUMN probe_mandarin text,
    ADD COLUMN probe_chinese text,
    ADD COLUMN probe_sidecar text,
    ADD COLUMN probe_atmos text,
    ADD COLUMN probe_caption_review text,
    ADD COLUMN probe_subtitle_target text,
    ADD COLUMN probe_pixel_format text,
    ADD COLUMN probe_video_profile text,
    ADD COLUMN probe_frame_rate text,
    ADD COLUMN probe_hdr_format text,
    ADD COLUMN probe_duration double precision,
    ADD COLUMN probe_width integer,
    ADD COLUMN probe_height integer,
    ADD COLUMN probe_bitrate bigint,
    ADD COLUMN probe_video_bitrate bigint,
    ADD COLUMN probe_file_bytes bigint,
    ADD COLUMN probe_audio text[],
    ADD COLUMN probe_track_labels text[];
UPDATE mymedia.catalog_item SET
    probe_present=probe_extra IS DISTINCT FROM NULL OR probe IS DISTINCT FROM NULL,
    receipt_tag=(probe_extra)."generatedSubtitle".tag,
    receipt_timing=(probe_extra)."generatedSubtitle"."timingSource",
    has_segments=(probe_extra).segments IS DISTINCT FROM NULL,
    probe_video=(probe)."video",
    probe_resolution=(probe)."resolution",
    probe_container=(probe)."container",
    probe_range=(probe)."range",
    probe_hdr=(probe)."hdr",
    probe_mandarin=(probe)."mandarin",
    probe_chinese=(probe)."chinese",
    probe_sidecar=(probe)."sidecar",
    probe_atmos=(probe)."atmos",
    probe_caption_review=(probe)."captionReview",
    probe_subtitle_target=(probe)."subtitleTarget",
    probe_pixel_format=(probe)."pixelFormat",
    probe_video_profile=(probe)."videoProfile",
    probe_frame_rate=(probe)."frameRate",
    probe_hdr_format=(probe)."hdrFormat",
    probe_duration=(probe)."duration",
    probe_width=(probe)."width",
    probe_height=(probe)."height",
    probe_bitrate=(probe)."bitrate",
    probe_video_bitrate=(probe)."videoBitrate",
    probe_file_bytes=(probe)."fileBytes",
    probe_audio=(probe)."audio",
    probe_track_labels=(probe)."trackLabels";
CREATE TABLE mymedia.detected_segment (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE,
    kind text CHECK(kind IN ('op','ed','recap','preview')),
    starts numeric, ends numeric, source text, locked boolean,
    PRIMARY KEY(item_id,kind)
);
INSERT INTO mymedia.detected_segment
SELECT id,'op',(probe_extra).segments.op.start,(probe_extra).segments.op."end",
       (probe_extra).segments.op.source,(probe_extra).segments.op.locked
FROM mymedia.catalog_item WHERE (probe_extra).segments.op IS DISTINCT FROM NULL;
INSERT INTO mymedia.detected_segment
SELECT id,'ed',(probe_extra).segments.ed.start,(probe_extra).segments.ed."end",
       (probe_extra).segments.ed.source,(probe_extra).segments.ed.locked
FROM mymedia.catalog_item WHERE (probe_extra).segments.ed IS DISTINCT FROM NULL;
INSERT INTO mymedia.detected_segment
SELECT id,'recap',(probe_extra).segments.recap.start,(probe_extra).segments.recap."end",
       (probe_extra).segments.recap.source,(probe_extra).segments.recap.locked
FROM mymedia.catalog_item WHERE (probe_extra).segments.recap IS DISTINCT FROM NULL;
INSERT INTO mymedia.detected_segment
SELECT id,'preview',(probe_extra).segments.preview.start,(probe_extra).segments.preview."end",
       (probe_extra).segments.preview.source,(probe_extra).segments.preview.locked
FROM mymedia.catalog_item WHERE (probe_extra).segments.preview IS DISTINCT FROM NULL;

CREATE TABLE mymedia.reserved_rejection (
    item_id uuid REFERENCES mymedia.subtitle_job ON DELETE CASCADE,
    position integer CHECK(position>0), source text, reason text, extra mymedia.extension_field[],
    PRIMARY KEY(item_id,position)
);
INSERT INTO mymedia.reserved_rejection
SELECT item_id,n,(reserved_rejections[n]).source,(reserved_rejections[n]).reason,(reserved_rejections[n]).extra
FROM mymedia.subtitle_job CROSS JOIN LATERAL generate_subscripts(reserved_rejections,1) n;
ALTER TABLE mymedia.subtitle_job DROP COLUMN reserved_rejections;
ALTER TABLE mymedia.catalog_item ADD COLUMN scan_properties mymedia.extension_field[];
UPDATE mymedia.catalog_item SET scan_properties=(probe_extra)._extensions WHERE cardinality((probe_extra)._extensions)>0;
CREATE TABLE mymedia.probe_property (
    item_id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,ordinal),
    FOREIGN KEY(item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.probe_property
SELECT p.id,n,(p.scan_properties[n]).path,(p.scan_properties[n]).kind,(p.scan_properties[n]).string_value,
       (p.scan_properties[n]).number_value,(p.scan_properties[n]).boolean_value
FROM mymedia.catalog_item p CROSS JOIN LATERAL generate_subscripts(p.scan_properties,1) n;
ALTER TABLE mymedia.catalog_item DROP COLUMN scan_properties;
CREATE TABLE mymedia.rejection_property (
    item_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,position,ordinal),
    FOREIGN KEY(item_id,position) REFERENCES mymedia.reserved_rejection(item_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.rejection_property
SELECT p.item_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.reserved_rejection p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.reserved_rejection DROP COLUMN extra;
CREATE TABLE mymedia.track_property (
    item_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,position,ordinal),
    FOREIGN KEY(item_id,position) REFERENCES mymedia.catalog_track(item_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.track_property
SELECT p.item_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.catalog_track p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
SET CONSTRAINTS ALL IMMEDIATE;
ALTER TABLE mymedia.catalog_track DROP COLUMN extra;
CREATE TABLE mymedia.content_property (
    item_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,position,ordinal),
    FOREIGN KEY(item_id,position) REFERENCES mymedia.catalog_content(item_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.content_property
SELECT p.item_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.catalog_content p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.catalog_content DROP COLUMN extra;

ALTER TABLE mymedia.catalog_item DROP COLUMN probe, DROP COLUMN probe_extra;
CREATE VIEW mymedia.review_file AS
 SELECT c.id,
    c.library_id,
    c.root,
    c.path,
    c.fingerprint,
    c.series,
    c.year,
    c.season,
    c.episode,
    c.problem,
    c.revision,
    d.digest,
    d.links,
    (split_part(c.fingerprint, ':'::text, 1) || ':'::text) || split_part(c.fingerprint, ':'::text, 2) AS inode,
    split_part(c.fingerprint, ':'::text, 3) AS bytes,
    c.probe_present,
    c.probe_video,
    c.probe_resolution,
    c.probe_container,
    c.probe_range,
    c.probe_hdr,
    c.probe_mandarin,
    c.probe_chinese,
    c.probe_sidecar,
    c.probe_atmos,
    c.probe_caption_review,
    c.probe_subtitle_target,
    c.probe_pixel_format,
    c.probe_video_profile,
    c.probe_frame_rate,
    c.probe_hdr_format,
    c.probe_duration,
    c.probe_width,
    c.probe_height,
    c.probe_bitrate,
    c.probe_video_bitrate,
    c.probe_file_bytes,
    c.probe_audio,
    c.probe_track_labels,
    c.receipt_tag,
    c.generated_subtitle_digest,
    c.receipt_timing
   FROM mymedia.catalog_item c
     JOIN mymedia.library l ON l.id = c.library_id
     LEFT JOIN mymedia.file_digest d ON d.item_id = c.id AND d.fingerprint = c.fingerprint
  WHERE NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND NOT l.retired AND (l.kind = ANY (ARRAY['movie'::text, 'series'::text, 'anime'::text, 'documentary'::text])) AND (c.root = ANY (l.roots)) AND split_part(c.fingerprint, ':'::text, 3) ~ '^[1-9][0-9]*$'::text;

CREATE VIEW mymedia.catalog AS SELECT * FROM mymedia.catalog_item;
DROP TYPE mymedia.probe, mymedia.probe_supplement, mymedia.subtitle_receipt,
    mymedia.subtitle_rejection, mymedia.detected_segments, mymedia.detected_mark, mymedia.track_value;

-- Provider-specific fields remain attached to their original owners.
CREATE TABLE mymedia.anime_broadcast_property (
    subject integer, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(subject,position,ordinal),
    FOREIGN KEY(subject,position) REFERENCES mymedia.anime_broadcast(subject,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.anime_broadcast_property
SELECT p.subject,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.anime_broadcast p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.anime_broadcast DROP COLUMN extra;
CREATE TABLE mymedia.anime_relation_property (
    subject text, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(subject,position,ordinal),
    FOREIGN KEY(subject,position) REFERENCES mymedia.anime_relation(subject,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.anime_relation_property
SELECT p.subject,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.anime_relation p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.anime_relation DROP COLUMN extra;
CREATE TABLE mymedia.collection_part_property (
    external_id text, language text, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(external_id,language,position,ordinal),
    FOREIGN KEY(external_id,language,position) REFERENCES mymedia.collection_part(external_id,language,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.collection_part_property
SELECT p.external_id,p.language,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.collection_part p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.collection_part DROP COLUMN extra;
CREATE TABLE mymedia.episode_target_property (
    bangumi_episode integer, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(bangumi_episode,position,ordinal),
    FOREIGN KEY(bangumi_episode,position) REFERENCES mymedia.episode_target(bangumi_episode,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.episode_target_property
SELECT p.bangumi_episode,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.episode_target p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.episode_target DROP COLUMN extra;
CREATE TABLE mymedia.guide_episode_property (
    provider text, external_id text, language text, mapping text, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(provider,external_id,language,mapping,position,ordinal),
    FOREIGN KEY(provider,external_id,language,mapping,position) REFERENCES mymedia.guide_episode(provider,external_id,language,mapping,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.guide_episode_property
SELECT p.provider,p.external_id,p.language,p.mapping,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.guide_episode p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.guide_episode DROP COLUMN extra;
CREATE TABLE mymedia.plan_path_property (
    plan_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(plan_id,position,ordinal),
    FOREIGN KEY(plan_id,position) REFERENCES mymedia.plan_path(plan_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.plan_path_property
SELECT p.plan_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.plan_path p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.plan_path DROP COLUMN extra;
CREATE TABLE mymedia.plan_receipt_property (
    plan_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(plan_id,position,ordinal),
    FOREIGN KEY(plan_id,position) REFERENCES mymedia.plan_receipt(plan_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.plan_receipt_property
SELECT p.plan_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.plan_receipt p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.plan_receipt DROP COLUMN extra;
CREATE TABLE mymedia.sample_slice_property (
    item_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,position,ordinal),
    FOREIGN KEY(item_id,position) REFERENCES mymedia.sample_slice(item_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.sample_slice_property
SELECT p.item_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.sample_slice p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.sample_slice DROP COLUMN extra;
CREATE TABLE mymedia.subject_target_property (
    bangumi integer, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(bangumi,position,ordinal),
    FOREIGN KEY(bangumi,position) REFERENCES mymedia.subject_target(bangumi,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.subject_target_property
SELECT p.bangumi,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.subject_target p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.subject_target DROP COLUMN extra;
CREATE TABLE mymedia.anime_identification_property (
    item_id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(item_id,ordinal),
    FOREIGN KEY(item_id) REFERENCES mymedia.anime_identification(item_id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.anime_identification_property
SELECT p.item_id,n,(p.verified_extra[n]).path,(p.verified_extra[n]).kind,(p.verified_extra[n]).string_value,
       (p.verified_extra[n]).number_value,(p.verified_extra[n]).boolean_value
FROM mymedia.anime_identification p CROSS JOIN LATERAL generate_subscripts(p.verified_extra,1) n;
ALTER TABLE mymedia.anime_identification DROP COLUMN verified_extra;
CREATE TABLE mymedia.library_property (
    id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(id,ordinal),
    FOREIGN KEY(id) REFERENCES mymedia.library(id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.library_property
SELECT p.id,n,(p.rule_extensions[n]).path,(p.rule_extensions[n]).kind,(p.rule_extensions[n]).string_value,
       (p.rule_extensions[n]).number_value,(p.rule_extensions[n]).boolean_value
FROM mymedia.library p CROSS JOIN LATERAL generate_subscripts(p.rule_extensions,1) n;
ALTER TABLE mymedia.library DROP COLUMN rule_extensions;
CREATE TABLE mymedia.intent_property (
    id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(id,ordinal),
    FOREIGN KEY(id) REFERENCES mymedia.file_plan(id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.intent_property
SELECT p.id,n,(p.intent_extra[n]).path,(p.intent_extra[n]).kind,(p.intent_extra[n]).string_value,
       (p.intent_extra[n]).number_value,(p.intent_extra[n]).boolean_value
FROM mymedia.file_plan p CROSS JOIN LATERAL generate_subscripts(p.intent_extra,1) n;
ALTER TABLE mymedia.file_plan DROP COLUMN intent_extra;
CREATE TABLE mymedia.manifest_property (
    id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(id,ordinal),
    FOREIGN KEY(id) REFERENCES mymedia.file_plan(id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.manifest_property
SELECT p.id,n,(p.manifest_extra[n]).path,(p.manifest_extra[n]).kind,(p.manifest_extra[n]).string_value,
       (p.manifest_extra[n]).number_value,(p.manifest_extra[n]).boolean_value
FROM mymedia.file_plan p CROSS JOIN LATERAL generate_subscripts(p.manifest_extra,1) n;
ALTER TABLE mymedia.file_plan DROP COLUMN manifest_extra;
CREATE TABLE mymedia.metadata_response_property (
    digest text,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(digest,ordinal),
    FOREIGN KEY(digest) REFERENCES mymedia.metadata_response(digest) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.metadata_response_property
SELECT p.digest,n,(p.payload[n]).path,(p.payload[n]).kind,(p.payload[n]).string_value,
       (p.payload[n]).number_value,(p.payload[n]).boolean_value
FROM mymedia.metadata_response p CROSS JOIN LATERAL generate_subscripts(p.payload,1) n;
ALTER TABLE mymedia.metadata_response DROP COLUMN payload;
CREATE TABLE mymedia.request_property (
    id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(id,ordinal),
    FOREIGN KEY(id) REFERENCES mymedia.harvest(id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.request_property
SELECT p.id,n,(p.request_extra[n]).path,(p.request_extra[n]).kind,(p.request_extra[n]).string_value,
       (p.request_extra[n]).number_value,(p.request_extra[n]).boolean_value
FROM mymedia.harvest p CROSS JOIN LATERAL generate_subscripts(p.request_extra,1) n;
ALTER TABLE mymedia.harvest DROP COLUMN request_extra;

ALTER TABLE mymedia.appearance
    ADD COLUMN configured boolean NOT NULL DEFAULT false,
    ADD COLUMN pref_theme text,
    ADD COLUMN pref_columns integer,
    ADD COLUMN pref_appearance text,
    ADD COLUMN pref_tint numeric[],
    ADD COLUMN pref_poster_tint boolean,
    ADD COLUMN pref_wallpaper text,
    ADD COLUMN pref_blur numeric,
    ADD COLUMN pref_font text,
    ADD COLUMN pref_size integer,
    ADD COLUMN pref_radius integer,
    ADD COLUMN pref_spacing integer,
    ADD COLUMN pref_poster_width integer,
    ADD COLUMN pref_layout text,
    ADD COLUMN pref_sidebar text[],
    ADD COLUMN pref_hidden text[],
    ADD COLUMN pref_motion boolean,
    ADD COLUMN extra mymedia.extension_field[];
UPDATE mymedia.appearance SET
    configured=settings IS DISTINCT FROM NULL,
    pref_theme=(settings)."theme",
    pref_columns=(settings)."columns",
    pref_appearance=(settings)."appearance",
    pref_tint=(settings)."tint",
    pref_poster_tint=(settings)."posterTint",
    pref_wallpaper=(settings)."wallpaper",
    pref_blur=(settings)."blur",
    pref_font=(settings)."font",
    pref_size=(settings)."size",
    pref_radius=(settings)."radius",
    pref_spacing=(settings)."spacing",
    pref_poster_width=(settings)."posterWidth",
    pref_layout=(settings)."layout",
    pref_sidebar=(settings)."sidebar",
    pref_hidden=(settings)."hidden",
    pref_motion=(settings)."motion",
    extra=(settings)._extensions;
CREATE TABLE mymedia.appearance_property (
    singleton boolean,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(singleton,ordinal),
    FOREIGN KEY(singleton) REFERENCES mymedia.appearance(singleton) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.appearance_property
SELECT p.singleton,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.appearance p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.appearance DROP COLUMN extra;

ALTER TABLE mymedia.appearance DROP COLUMN settings;
DROP TYPE mymedia.theme;
DROP FUNCTION mymedia.value_of, mymedia.attribute;

CREATE OR REPLACE FUNCTION mymedia.catalog_names(series text, title text, original text, release text, aliases text, other text)
RETURNS text[] LANGUAGE plpgsql IMMUTABLE PARALLEL SAFE AS $$
DECLARE
    label text;
    names text[];
BEGIN
    FOREACH label IN ARRAY ARRAY[series,title,original,release]||string_to_array(coalesce(aliases,''),'、')
        ||string_to_array(coalesce(other,''),'、') LOOP
        label:=mymedia.name_key(label);
        IF length(label)>=2 AND array_position(names,label) IS NULL THEN names:=array_append(names,label); END IF;
    END LOOP;
    RETURN names;
END $$;

CREATE OR REPLACE FUNCTION mymedia.log_root_state() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE path text;
BEGIN
    FOREACH path IN ARRAY NEW.unavailable LOOP
        IF NOT path=ANY(OLD.unavailable) THEN
            INSERT INTO mymedia.event_log(category,subject,message,warning)
            VALUES ('scan',NEW.id,'媒体目录不可用，请检查挂载及读写权限 · '||path,true);
        END IF;
    END LOOP;
    FOREACH path IN ARRAY OLD.unavailable LOOP
        IF path=ANY(NEW.roots) AND NOT path=ANY(NEW.unavailable) THEN
            INSERT INTO mymedia.event_log(category,subject,message,warning)
            VALUES ('scan',NEW.id,'媒体目录已恢复读写 · '||path,false);
        END IF;
    END LOOP;
    RETURN NULL;
END $$;

-- Position zero holds the merged fields. Positive positions follow provider order.
CREATE TABLE mymedia.harvest_choice (
    job_id uuid REFERENCES mymedia.harvest ON DELETE CASCADE, position integer CHECK(position>0),
    provider text,
    id text,
    title text,
    original_title text,
    match_titles text[],
    year integer,
    original_languages text[],
    cover_url text,
    extra mymedia.extension_field[], PRIMARY KEY(job_id,position)
);
INSERT INTO mymedia.harvest_choice
SELECT id,n,(candidates[n]).provider,(candidates[n]).id,(candidates[n]).title,(candidates[n]).original_title,(candidates[n]).match_titles,(candidates[n]).year,(candidates[n]).original_languages,(candidates[n]).cover_url,(candidates[n])._extensions
FROM mymedia.harvest CROSS JOIN LATERAL generate_subscripts(candidates,1) n;
CREATE TABLE mymedia.choice_property (
    job_id uuid, position integer,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(job_id,position,ordinal),
    FOREIGN KEY(job_id,position) REFERENCES mymedia.harvest_choice(job_id,position) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.choice_property
SELECT p.job_id,p.position,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.harvest_choice p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.harvest_choice DROP COLUMN extra;

CREATE TABLE mymedia.harvest_record (
    job_id uuid PRIMARY KEY REFERENCES mymedia.harvest ON DELETE CASCADE,
    schema_version integer,
    media_type text,
    query text,
    metadata_languages text[],
    source_files text[],
    identity_provider text,
    identity_id text,
    has_identity boolean,
    has_sources boolean,extra mymedia.extension_field[]
);
INSERT INTO mymedia.harvest_record
SELECT id,(record).schema_version,(record).media_type,(record).query,(record).metadata_languages,(record).source_files,(record).identity.provider,(record).identity.id,
    (record).identity IS DISTINCT FROM NULL,(record).sources IS NOT NULL,(record)._extensions
FROM mymedia.harvest WHERE record IS DISTINCT FROM NULL;
CREATE TABLE mymedia.record_property (
    job_id uuid,
    ordinal integer CHECK(ordinal>0), path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('string','boolean','number','object','array','null')),
    string_value text, number_value numeric, boolean_value boolean,
    PRIMARY KEY(job_id,ordinal),
    FOREIGN KEY(job_id) REFERENCES mymedia.harvest_record(job_id) ON DELETE CASCADE ON UPDATE CASCADE
);
INSERT INTO mymedia.record_property
SELECT p.job_id,n,(p.extra[n]).path,(p.extra[n]).kind,(p.extra[n]).string_value,
       (p.extra[n]).number_value,(p.extra[n]).boolean_value
FROM mymedia.harvest_record p CROSS JOIN LATERAL generate_subscripts(p.extra,1) n;
ALTER TABLE mymedia.harvest_record DROP COLUMN extra;

CREATE TABLE mymedia.harvest_snapshot (
    job_id uuid REFERENCES mymedia.harvest_record ON DELETE CASCADE, position integer CHECK(position>=0),
    provider text,
    url text,
    status text,
    note text,
    has_fields boolean,
    has_episodes boolean,
    has_rating boolean,
    has_imdb_rating boolean,
    title text,
    original_title text,
    original_languages text[],
    cover_url text,
    backdrop_url text,
    imdb_id text,
    tmdb_id text,
    bangumi_id text,
    tvmaze_id text,
    dvd_id text,
    content_id text,
    title_original text,
    title_en text,
    description text,
    description_original text,
    overview text,
    synopsis text,
    release_date text,
    end_date text,
    year integer,
    episode_count integer,
    runtime_minutes integer,
    actors text[],
    actresses text[],
    voice_actors text[],
    other_cast text[],
    genres text[],
    countries text[],
    languages text[],
    tags text[],
    directors text[],
    studios text[],
    rating_value numeric,
    rating_scale numeric,
    rating_count numeric,
    imdb_rating_value numeric,
    imdb_rating_scale numeric,
    imdb_rating_count numeric,
    episodes mymedia.harvest_episode[],PRIMARY KEY(job_id,position)
);
INSERT INTO mymedia.harvest_snapshot
SELECT id,0,NULL,NULL,NULL,NULL,((record).fields) IS DISTINCT FROM NULL,((record).fields).episodes IS NOT NULL,((record).fields).rating IS DISTINCT FROM NULL,((record).fields).imdb_rating IS DISTINCT FROM NULL,
    ((record).fields).title,((record).fields).original_title,((record).fields).original_languages,((record).fields).cover_url,((record).fields).backdrop_url,((record).fields).imdb_id,((record).fields).tmdb_id,((record).fields).bangumi_id,((record).fields).tvmaze_id,((record).fields).dvd_id,((record).fields).content_id,((record).fields).title_original,((record).fields).title_en,((record).fields).description,((record).fields).description_original,((record).fields).overview,((record).fields).synopsis,((record).fields).release_date,((record).fields).end_date,((record).fields).year,((record).fields).episode_count,((record).fields).runtime_minutes,((record).fields).actors,((record).fields).actresses,((record).fields).voice_actors,((record).fields).other_cast,((record).fields).genres,((record).fields).countries,((record).fields).languages,((record).fields).tags,((record).fields).directors,((record).fields).studios,
    (((record).fields).rating).value,(((record).fields).rating).scale,(((record).fields).rating).count,(((record).fields).imdb_rating).value,(((record).fields).imdb_rating).scale,(((record).fields).imdb_rating).count,((record).fields).episodes
FROM mymedia.harvest WHERE record IS DISTINCT FROM NULL;
INSERT INTO mymedia.harvest_snapshot
SELECT id,n,((record).sources[n]).provider,((record).sources[n]).url,((record).sources[n]).status,((record).sources[n]).note,(((record).sources[n]).fields) IS DISTINCT FROM NULL,(((record).sources[n]).fields).episodes IS NOT NULL,(((record).sources[n]).fields).rating IS DISTINCT FROM NULL,(((record).sources[n]).fields).imdb_rating IS DISTINCT FROM NULL,
    (((record).sources[n]).fields).title,(((record).sources[n]).fields).original_title,(((record).sources[n]).fields).original_languages,(((record).sources[n]).fields).cover_url,(((record).sources[n]).fields).backdrop_url,(((record).sources[n]).fields).imdb_id,(((record).sources[n]).fields).tmdb_id,(((record).sources[n]).fields).bangumi_id,(((record).sources[n]).fields).tvmaze_id,(((record).sources[n]).fields).dvd_id,(((record).sources[n]).fields).content_id,(((record).sources[n]).fields).title_original,(((record).sources[n]).fields).title_en,(((record).sources[n]).fields).description,(((record).sources[n]).fields).description_original,(((record).sources[n]).fields).overview,(((record).sources[n]).fields).synopsis,(((record).sources[n]).fields).release_date,(((record).sources[n]).fields).end_date,(((record).sources[n]).fields).year,(((record).sources[n]).fields).episode_count,(((record).sources[n]).fields).runtime_minutes,(((record).sources[n]).fields).actors,(((record).sources[n]).fields).actresses,(((record).sources[n]).fields).voice_actors,(((record).sources[n]).fields).other_cast,(((record).sources[n]).fields).genres,(((record).sources[n]).fields).countries,(((record).sources[n]).fields).languages,(((record).sources[n]).fields).tags,(((record).sources[n]).fields).directors,(((record).sources[n]).fields).studios,
    ((((record).sources[n]).fields).rating).value,((((record).sources[n]).fields).rating).scale,((((record).sources[n]).fields).rating).count,((((record).sources[n]).fields).imdb_rating).value,((((record).sources[n]).fields).imdb_rating).scale,((((record).sources[n]).fields).imdb_rating).count,(((record).sources[n]).fields).episodes
FROM mymedia.harvest CROSS JOIN LATERAL generate_subscripts((record).sources,1) n;
CREATE TABLE mymedia.harvest_chapter (
    job_id uuid, source_position integer, position integer CHECK(position>0),
    id bigint,
    url text,
    date text,
    number numeric,
    season integer,
    title text,
    title_cn text,
    title_original text,
    description text,
    runtime_minutes integer,
    PRIMARY KEY(job_id,source_position,position),
    FOREIGN KEY(job_id,source_position) REFERENCES mymedia.harvest_snapshot ON DELETE CASCADE
);
INSERT INTO mymedia.harvest_chapter
SELECT job_id,position,n,(episodes[n]).id,(episodes[n]).url,(episodes[n]).date,(episodes[n]).number,(episodes[n]).season,(episodes[n]).title,(episodes[n]).title_cn,(episodes[n]).title_original,(episodes[n]).description,(episodes[n]).runtime_minutes
FROM mymedia.harvest_snapshot CROSS JOIN LATERAL generate_subscripts(episodes,1) n;
ALTER TABLE mymedia.harvest_snapshot DROP COLUMN episodes;
ALTER TABLE mymedia.harvest ALTER COLUMN work_id DROP EXPRESSION,
    DROP COLUMN result_title,DROP COLUMN original_languages,DROP COLUMN record,DROP COLUMN candidates;
DROP TYPE mymedia.harvest_candidate,mymedia.harvest_result,mymedia.harvest_identity,
    mymedia.harvest_source,mymedia.harvest_fields,mymedia.harvest_episode,mymedia.harvest_rating;
DROP TYPE mymedia.extension_field,mymedia.extension_kind;

-- A completed subtitle receipt and a pending reservation have separate lifetimes.
CREATE TABLE mymedia.subtitle_rejected_source (
    item_id uuid REFERENCES mymedia.catalog_item ON DELETE CASCADE,
    source text, reason text NOT NULL, PRIMARY KEY(item_id,source)
);
INSERT INTO mymedia.subtitle_rejected_source
SELECT item_id,path[3],string_value FROM mymedia.probe_property
WHERE path[1:2]=ARRAY['generatedSubtitle','rejectedSources'] AND cardinality(path)=3 AND kind='string';
DELETE FROM mymedia.probe_property
WHERE path[1:2]=ARRAY['generatedSubtitle','rejectedSources'] AND cardinality(path)=3 AND kind='string';

CREATE FUNCTION mymedia.clear_receipt() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.subtitle_rejected_source WHERE item_id=NEW.id;
    DELETE FROM mymedia.probe_property WHERE item_id=NEW.id AND path[1]='generatedSubtitle';
    RETURN NULL;
END $$;
CREATE TRIGGER clear_receipt AFTER UPDATE OF generated_subtitle_digest ON mymedia.catalog_item
FOR EACH ROW WHEN (OLD.generated_subtitle_digest IS DISTINCT FROM NEW.generated_subtitle_digest)
EXECUTE FUNCTION mymedia.clear_receipt();

CREATE FUNCTION mymedia.reset_verified_fields() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM mymedia.anime_identification_property WHERE item_id=NEW.item_id;
    RETURN NULL;
END $$;
CREATE TRIGGER reset_verified_fields AFTER UPDATE OF verified_kind,verified_tmdb_id,verified_season,verified_episode
ON mymedia.anime_identification FOR EACH ROW EXECUTE FUNCTION mymedia.reset_verified_fields();

-- Keep the archive guard byte-for-byte compatible with reserved subtitle jobs.
DROP FUNCTION mymedia.subtitle_identity(mymedia.library,mymedia.catalog_item);
CREATE FUNCTION mymedia.subtitle_identity(item uuid) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,c.provider,c.external_id,c.year,c.season,c.episode,
        c.meta_title,c.meta_original,c.meta_date,
        ('title'=ANY(c.locked) OR c.meta_verified_title IS NOT TRUE)::text,
        ('original'=ANY(c.locked) OR c.meta_verified_original IS NOT TRUE)::text
    ]::text,'UTF8')),'hex')
    FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.id=item
$$;
