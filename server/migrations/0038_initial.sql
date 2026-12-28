-- MyMedia schema 38. Run once inside the setup transaction on an empty database.
-- Installed databases use the versioned upgrade steps under legacy/.

CREATE SCHEMA mymedia;

-- Tables and keys

CREATE TABLE mymedia.anime_archive (
    singleton boolean DEFAULT true NOT NULL,
    revision text NOT NULL,
    synced_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT anime_archive_singleton_check CHECK (singleton),
    CONSTRAINT anime_archive_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.anime_broadcast (
    subject integer NOT NULL,
    "position" integer NOT NULL,
    id integer NOT NULL,
    number integer NOT NULL,
    air date,
    CONSTRAINT anime_broadcast_position_check CHECK (("position" > 0)),
    CONSTRAINT anime_broadcast_pkey PRIMARY KEY (subject, "position")
);

CREATE TABLE mymedia.anime_broadcast_property (
    subject integer NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT anime_broadcast_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT anime_broadcast_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT anime_broadcast_property_pkey PRIMARY KEY (subject, "position", ordinal)
);

CREATE TABLE mymedia.anime_catalog (
    subject integer NOT NULL,
    title text NOT NULL,
    original text NOT NULL,
    platform text NOT NULL,
    premiere date,
    expected integer,
    sequels integer[] NOT NULL,
    CONSTRAINT anime_catalog_subject_check CHECK ((subject > 0)),
    CONSTRAINT anime_catalog_pkey PRIMARY KEY (subject)
);

CREATE TABLE mymedia.anime_episode (
    bangumi_episode integer NOT NULL,
    bangumi integer NOT NULL,
    CONSTRAINT anime_episode_bangumi_episode_check CHECK ((bangumi_episode > 0)),
    CONSTRAINT anime_episode_pkey PRIMARY KEY (bangumi_episode)
);

CREATE TABLE mymedia.anime_identification (
    item_id uuid NOT NULL,
    fingerprint text NOT NULL,
    bangumi_episode integer,
    air date NOT NULL,
    verified_kind text,
    verified_tmdb_id integer,
    verified_season integer,
    verified_episode integer,
    CONSTRAINT anime_identification_bangumi_episode_check CHECK ((bangumi_episode > 0)),
    CONSTRAINT has_identity CHECK (((bangumi_episode IS NOT NULL) OR (verified_tmdb_id IS NOT NULL))),
    CONSTRAINT anime_identification_pkey PRIMARY KEY (item_id)
);

CREATE TABLE mymedia.anime_identification_property (
    item_id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT anime_identification_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT anime_identification_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT anime_identification_property_pkey PRIMARY KEY (item_id, ordinal)
);

CREATE TABLE mymedia.anime_relation (
    subject text NOT NULL,
    "position" integer NOT NULL,
    id text,
    title text,
    relation text,
    CONSTRAINT anime_relation_position_check CHECK (("position" > 0)),
    CONSTRAINT anime_relation_pkey PRIMARY KEY (subject, "position")
);

CREATE TABLE mymedia.anime_mapping_release (
    singleton boolean DEFAULT true NOT NULL,
    revision text NOT NULL,
    generated_at timestamp with time zone NOT NULL,
    synced_at timestamp with time zone DEFAULT now() NOT NULL,
    subjects integer NOT NULL,
    episodes integer NOT NULL,
    CONSTRAINT anime_mapping_release_episodes_check CHECK ((episodes > 0)),
    CONSTRAINT anime_mapping_release_singleton_check CHECK (singleton),
    CONSTRAINT anime_mapping_release_subjects_check CHECK ((subjects > 0)),
    CONSTRAINT anime_mapping_release_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.anime_subject (
    bangumi integer NOT NULL,
    CONSTRAINT anime_subject_bangumi_check CHECK ((bangumi > 0)),
    CONSTRAINT anime_subject_pkey PRIMARY KEY (bangumi)
);

CREATE TABLE mymedia.subject_target (
    bangumi integer NOT NULL,
    "position" integer NOT NULL,
    kind text,
    tmdb_id integer,
    season integer,
    episode integer,
    CONSTRAINT subject_target_position_check CHECK (("position" > 0)),
    CONSTRAINT subject_target_pkey PRIMARY KEY (bangumi, "position")
);

CREATE TABLE mymedia.anime_relation_property (
    subject text NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT anime_relation_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT anime_relation_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT anime_relation_property_pkey PRIMARY KEY (subject, "position", ordinal)
);

CREATE TABLE mymedia.appearance (
    singleton boolean DEFAULT true NOT NULL,
    revision bigint DEFAULT 0 NOT NULL,
    configured boolean DEFAULT false NOT NULL,
    pref_theme text,
    pref_columns integer,
    pref_appearance text,
    pref_tint numeric[],
    pref_poster_tint boolean,
    pref_wallpaper text,
    pref_blur numeric,
    pref_font text,
    pref_size integer,
    pref_radius integer,
    pref_spacing integer,
    pref_poster_width integer,
    pref_layout text,
    pref_sidebar text[],
    pref_hidden text[],
    pref_motion boolean,
    CONSTRAINT appearance_singleton_check CHECK (singleton),
    CONSTRAINT appearance_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.appearance_property (
    singleton boolean NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT appearance_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT appearance_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT appearance_property_pkey PRIMARY KEY (singleton, ordinal)
);

CREATE TABLE mymedia.bangumi_relations (
    subject text NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT bangumi_relations_pkey PRIMARY KEY (subject)
);

CREATE TABLE mymedia.bookmark (
    id uuid NOT NULL,
    item_id uuid NOT NULL,
    start_seconds double precision NOT NULL,
    end_seconds double precision NOT NULL,
    name text DEFAULT ''::text NOT NULL,
    note text DEFAULT ''::text NOT NULL,
    revision integer DEFAULT 1 NOT NULL,
    removed boolean DEFAULT false NOT NULL,
    created timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT bookmark_check CHECK (((end_seconds = (0)::double precision) OR ((end_seconds > start_seconds) AND (end_seconds < 'Infinity'::double precision)))),
    CONSTRAINT bookmark_start_seconds_check CHECK (((start_seconds >= (0)::double precision) AND (start_seconds < 'Infinity'::double precision))),
    CONSTRAINT bookmark_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.catalog_item (
    id uuid DEFAULT gen_random_uuid() CONSTRAINT catalog_id_not_null NOT NULL,
    library_id uuid CONSTRAINT catalog_library_id_not_null NOT NULL,
    root text CONSTRAINT catalog_root_not_null NOT NULL,
    path text CONSTRAINT catalog_path_not_null NOT NULL,
    fingerprint text CONSTRAINT catalog_fingerprint_not_null NOT NULL,
    series text CONSTRAINT catalog_series_not_null NOT NULL,
    season text CONSTRAINT catalog_season_not_null NOT NULL,
    episode text CONSTRAINT catalog_episode_not_null NOT NULL,
    year text CONSTRAINT catalog_year_not_null NOT NULL,
    technical text CONSTRAINT catalog_technical_not_null NOT NULL,
    problem text CONSTRAINT catalog_problem_not_null NOT NULL,
    provider text CONSTRAINT catalog_provider_not_null NOT NULL,
    external_id text DEFAULT ''::text CONSTRAINT catalog_external_id_not_null NOT NULL,
    locked text[] DEFAULT '{}'::text[] CONSTRAINT catalog_locked_not_null NOT NULL,
    revision bigint DEFAULT 1 CONSTRAINT catalog_revision_not_null NOT NULL,
    missing_since timestamp with time zone,
    held boolean DEFAULT false CONSTRAINT catalog_held_not_null NOT NULL,
    removed boolean DEFAULT false CONSTRAINT catalog_removed_not_null NOT NULL,
    refresh_at timestamp with time zone,
    claim uuid,
    claimed_until timestamp with time zone,
    force_refresh boolean DEFAULT false CONSTRAINT catalog_force_refresh_not_null NOT NULL,
    note text DEFAULT ''::text CONSTRAINT catalog_note_not_null NOT NULL,
    thumbnail text DEFAULT ''::text CONSTRAINT catalog_thumbnail_not_null NOT NULL,
    added_at timestamp with time zone DEFAULT now() CONSTRAINT catalog_added_at_not_null NOT NULL,
    changed_at timestamp with time zone DEFAULT now() CONSTRAINT catalog_changed_at_not_null NOT NULL,
    manual_cut uuid,
    refresh_failures integer DEFAULT 0 CONSTRAINT catalog_refresh_failures_not_null NOT NULL,
    refreshed_at timestamp with time zone,
    refresh_priority integer DEFAULT 0 CONSTRAINT catalog_refresh_priority_not_null NOT NULL,
    refresh_hold text,
    meta_tags text,
    meta_companies text,
    meta_distributors text,
    meta_voices text,
    meta_directors text,
    meta_classification text,
    meta_runtime text,
    meta_duration text,
    meta_resolution text,
    meta_episode_count text,
    meta_season_count text,
    meta_title text,
    meta_original text,
    meta_summary text,
    meta_date text,
    meta_filming_date text,
    meta_episode_title text,
    meta_episode_summary text,
    meta_season_title text,
    meta_still text,
    meta_poster text,
    meta_season_poster text,
    meta_backdrop text,
    meta_landscape text,
    meta_logo text,
    meta_gallery text,
    meta_genres text,
    meta_characters text,
    meta_country text,
    meta_language text,
    meta_status text,
    meta_movie_series text,
    meta_media_type text,
    meta_group_id text,
    meta_bangumi_id text,
    meta_tmdb_hint text,
    meta_set_movie text,
    meta_set_id text,
    meta_episode_fallback text,
    meta_release_name text,
    meta_source_aliases text,
    meta_aliases text,
    meta_rating text,
    meta_votes text,
    meta_summary_source text,
    meta_episode_summary_source text,
    meta_cast text,
    meta_voice_actors text,
    meta_actresses text,
    meta_actors text,
    meta_other_cast text,
    meta_director text,
    meta_writer text,
    meta_studio text,
    meta_tagline text,
    meta_automatic boolean,
    meta_verified_title boolean,
    meta_verified_original boolean,
    meta_inferred_chapter boolean,
    episode_air_date date,
    has_tracks boolean DEFAULT false NOT NULL,
    generated_subtitle_digest text,
    probe_present boolean DEFAULT false NOT NULL,
    receipt_tag text,
    receipt_timing text,
    has_segments boolean DEFAULT false NOT NULL,
    probe_video text,
    probe_resolution text,
    probe_container text,
    probe_range text,
    probe_hdr text,
    probe_mandarin text,
    probe_chinese text,
    probe_sidecar text,
    probe_atmos text,
    probe_caption_review text,
    probe_subtitle_target text,
    probe_pixel_format text,
    probe_video_profile text,
    probe_frame_rate text,
    probe_hdr_format text,
    probe_duration double precision,
    probe_width integer,
    probe_height integer,
    probe_bitrate bigint,
    probe_video_bitrate bigint,
    probe_file_bytes bigint,
    probe_audio text[],
    probe_track_labels text[],
    CONSTRAINT catalog_refresh_hold_check CHECK ((refresh_hold = ANY (ARRAY['paused'::text, 'cancelled'::text]))),
    CONSTRAINT catalog_library_id_path_key UNIQUE (library_id, path),
    CONSTRAINT catalog_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.catalog_card (
    id uuid NOT NULL,
    library_id uuid,
    series text,
    year text,
    season text,
    episode text,
    provider text,
    external_id text,
    name text,
    title text,
    tag text,
    identity text,
    subject text,
    mapping text,
    thumbnail text,
    root text,
    missing_since timestamp with time zone,
    held boolean,
    broken boolean,
    active boolean,
    refresh_at timestamp with time zone,
    CONSTRAINT catalog_card_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.catalog_content (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    title text,
    section text,
    line bigint,
    start_ms bigint,
    CONSTRAINT catalog_content_position_check CHECK (("position" > 0)),
    CONSTRAINT catalog_content_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.catalog_credit (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    person_id text,
    name text,
    role text,
    character_name text,
    CONSTRAINT catalog_credit_position_check CHECK (("position" > 0)),
    CONSTRAINT catalog_credit_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.catalog_identifier (
    item_id uuid NOT NULL,
    provider text NOT NULL,
    external_id text NOT NULL,
    CONSTRAINT catalog_identifier_pkey PRIMARY KEY (item_id, provider)
);

CREATE TABLE mymedia.catalog_log (
    item_id uuid NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    message text NOT NULL
);

CREATE TABLE mymedia.catalog_property (
    item_id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT catalog_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT catalog_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT catalog_property_pkey PRIMARY KEY (item_id, ordinal)
);

CREATE TABLE mymedia.catalog_rating (
    item_id uuid NOT NULL,
    provider text NOT NULL,
    score text,
    votes text,
    CONSTRAINT catalog_rating_pkey PRIMARY KEY (item_id, provider)
);

CREATE TABLE mymedia.catalog_track (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    kind text,
    codec text,
    profile text,
    language text,
    title text,
    channels integer,
    rate text,
    bitrate text,
    profile_provided boolean DEFAULT false NOT NULL,
    CONSTRAINT catalog_track_position_check CHECK (("position" > 0)),
    CONSTRAINT catalog_track_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.catalog_translation (
    item_id uuid NOT NULL,
    field text NOT NULL,
    source_text text,
    translated text,
    target_language text,
    CONSTRAINT catalog_translation_pkey PRIMARY KEY (item_id, field)
);

CREATE TABLE mymedia.choice_property (
    job_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT choice_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT choice_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT choice_property_pkey PRIMARY KEY (job_id, "position", ordinal)
);

CREATE TABLE mymedia.collection_edit (
    library_id uuid NOT NULL,
    group_id text NOT NULL,
    title text,
    hidden boolean NOT NULL,
    custom boolean NOT NULL,
    CONSTRAINT collection_edit_pkey PRIMARY KEY (library_id, group_id)
);

CREATE TABLE mymedia.collection_member (
    library_id uuid NOT NULL,
    group_id text NOT NULL,
    operation text NOT NULL,
    "position" integer NOT NULL,
    part text NOT NULL,
    CONSTRAINT collection_member_operation_check CHECK ((operation = ANY (ARRAY['added'::text, 'excluded'::text, 'order'::text]))),
    CONSTRAINT collection_member_position_check CHECK (("position" > 0)),
    CONSTRAINT collection_member_pkey PRIMARY KEY (library_id, group_id, operation, "position")
);

CREATE TABLE mymedia.collection_part (
    external_id text NOT NULL,
    language text NOT NULL,
    "position" integer NOT NULL,
    part text NOT NULL,
    title text,
    original_title text,
    released text,
    poster text,
    CONSTRAINT collection_part_position_check CHECK (("position" > 0)),
    CONSTRAINT collection_part_pkey PRIMARY KEY (external_id, language, "position")
);

CREATE TABLE mymedia.collection_part_property (
    external_id text NOT NULL,
    language text NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT collection_part_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT collection_part_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT collection_part_property_pkey PRIMARY KEY (external_id, language, "position", ordinal)
);

CREATE TABLE mymedia.collection_settings (
    library_id uuid NOT NULL,
    revision bigint DEFAULT 0 NOT NULL,
    collapsed boolean DEFAULT true NOT NULL,
    CONSTRAINT collection_settings_pkey PRIMARY KEY (library_id)
);

CREATE TABLE mymedia.collection_source (
    external_id text NOT NULL,
    language text NOT NULL,
    title text NOT NULL,
    poster text NOT NULL,
    backdrop text NOT NULL,
    summary text NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT collection_source_pkey PRIMARY KEY (external_id, language)
);

CREATE TABLE mymedia.content_property (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT content_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT content_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT content_property_pkey PRIMARY KEY (item_id, "position", ordinal)
);

CREATE TABLE mymedia.credit_property (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT credit_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT credit_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT credit_property_pkey PRIMARY KEY (item_id, "position", ordinal)
);

CREATE TABLE mymedia.deep_check (
    item_id uuid NOT NULL,
    fingerprint text NOT NULL,
    due timestamp with time zone NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    status text DEFAULT 'queued'::text NOT NULL,
    lease uuid,
    automatic boolean DEFAULT false NOT NULL,
    priority integer DEFAULT 0 NOT NULL,
    control uuid DEFAULT gen_random_uuid() NOT NULL,
    started timestamp with time zone,
    progress double precision DEFAULT 0 NOT NULL,
    retry_at timestamp with time zone,
    failures integer DEFAULT 0 NOT NULL,
    finding_count integer DEFAULT 0 NOT NULL,
    CONSTRAINT deep_check_priority_check CHECK (((priority >= '-10'::integer) AND (priority <= 10))),
    CONSTRAINT deep_check_status_check CHECK ((status = ANY (ARRAY['queued'::text, 'running'::text, 'paused'::text, 'cancelled'::text, 'done'::text, 'failed'::text]))),
    CONSTRAINT deep_check_pkey PRIMARY KEY (item_id)
);

CREATE TABLE mymedia.deep_finding (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    kind text,
    at_seconds double precision,
    offset_ms bigint,
    byte_offset bigint,
    CONSTRAINT deep_finding_position_check CHECK (("position" > 0)),
    CONSTRAINT deep_finding_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.deep_schedule (
    library_id uuid NOT NULL,
    days integer NOT NULL,
    due timestamp with time zone,
    rate integer NOT NULL,
    revision bigint DEFAULT 1 NOT NULL,
    mib_per_second integer DEFAULT 0 NOT NULL,
    cron text DEFAULT ''::text NOT NULL,
    cpu_percent integer DEFAULT 100 NOT NULL,
    CONSTRAINT deep_schedule_cpu_percent_check CHECK (((cpu_percent >= 1) AND (cpu_percent <= 100))),
    CONSTRAINT deep_schedule_days_check CHECK ((days = ANY (ARRAY[0, 1, 7]))),
    CONSTRAINT deep_schedule_mib_per_second_check CHECK (((mib_per_second >= 0) AND (mib_per_second <= 1024))),
    CONSTRAINT deep_schedule_rate_check CHECK (((rate >= 1) AND (rate <= 3))),
    CONSTRAINT deep_schedule_pkey PRIMARY KEY (library_id)
);

CREATE TABLE mymedia.detected_segment (
    item_id uuid NOT NULL,
    kind text NOT NULL,
    starts numeric,
    ends numeric,
    source text,
    locked boolean,
    CONSTRAINT detected_segment_kind_check CHECK ((kind = ANY (ARRAY['op'::text, 'ed'::text, 'recap'::text, 'preview'::text]))),
    CONSTRAINT detected_segment_pkey PRIMARY KEY (item_id, kind)
);

CREATE TABLE mymedia.duplicate_ignore (
    library_id uuid NOT NULL,
    series text NOT NULL,
    year text NOT NULL,
    CONSTRAINT duplicate_ignore_pkey PRIMARY KEY (library_id, series, year)
);

CREATE TABLE mymedia.edition (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    media_id uuid NOT NULL,
    CONSTRAINT edition_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.episode_target (
    bangumi_episode integer NOT NULL,
    "position" integer NOT NULL,
    kind text,
    tmdb_id integer,
    season integer,
    episode integer,
    CONSTRAINT episode_target_position_check CHECK (("position" > 0)),
    CONSTRAINT episode_target_pkey PRIMARY KEY (bangumi_episode, "position")
);

CREATE TABLE mymedia.episode_override (
    library_id uuid NOT NULL,
    series text NOT NULL,
    year text NOT NULL,
    season integer NOT NULL,
    episode integer NOT NULL,
    action text NOT NULL,
    CONSTRAINT episode_override_action_check CHECK ((action = ANY (ARRAY['ignore'::text, 'expected'::text, 'present'::text]))),
    CONSTRAINT episode_override_pkey PRIMARY KEY (library_id, series, year, season, episode)
);

CREATE TABLE mymedia.guide (
    provider text NOT NULL,
    external_id text NOT NULL,
    language text NOT NULL,
    mapping text NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT guide_pkey PRIMARY KEY (provider, external_id, language, mapping)
);

CREATE TABLE mymedia.guide_episode (
    provider text NOT NULL,
    external_id text NOT NULL,
    language text NOT NULL,
    mapping text NOT NULL,
    "position" integer NOT NULL,
    season integer,
    episode integer,
    air date,
    title text,
    summary text,
    CONSTRAINT guide_episode_position_check CHECK (("position" > 0)),
    CONSTRAINT guide_episode_pkey PRIMARY KEY (provider, external_id, language, mapping, "position")
);

CREATE TABLE mymedia.library (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name text NOT NULL,
    kind text NOT NULL,
    language text NOT NULL,
    roots text[] NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    cron text DEFAULT ''::text NOT NULL,
    next_scan timestamp with time zone,
    naming text DEFAULT '{title}'::text NOT NULL,
    idle_only boolean DEFAULT false NOT NULL,
    unavailable text[] DEFAULT '{}'::text[] NOT NULL,
    provider text DEFAULT 'local'::text NOT NULL,
    dirty_at timestamp with time zone,
    reconcile_at timestamp with time zone DEFAULT (now() + '06:00:00'::interval) NOT NULL,
    rules_version bigint DEFAULT 1 NOT NULL,
    retired boolean DEFAULT false NOT NULL,
    cover bytea,
    rule_folders text,
    rule_extensions_list text,
    rule_globs text,
    rule_patterns text,
    rule_min_kib bigint,
    rule_min_seconds bigint,
    refresh_days integer,
    watch boolean DEFAULT true,
    CONSTRAINT library_check CHECK (((retired AND (cardinality(roots) = 0)) OR ((NOT retired) AND ((cardinality(roots) >= 1) AND (cardinality(roots) <= 32))))),
    CONSTRAINT library_kind_check CHECK ((kind = ANY (ARRAY['movie'::text, 'series'::text, 'anime'::text, 'documentary'::text, 'music'::text, 'novel'::text, 'comic'::text]))),
    CONSTRAINT library_name_key UNIQUE (name),
    CONSTRAINT library_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.episode_target_property (
    bangumi_episode integer NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT episode_target_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT episode_target_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT episode_target_property_pkey PRIMARY KEY (bangumi_episode, "position", ordinal)
);

CREATE TABLE mymedia.event_log (
    id bigint GENERATED ALWAYS AS IDENTITY,
    created timestamp with time zone DEFAULT clock_timestamp() NOT NULL,
    category text NOT NULL,
    subject uuid NOT NULL,
    message text NOT NULL,
    warning boolean NOT NULL,
    CONSTRAINT event_log_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.event_policy (
    singleton boolean DEFAULT true NOT NULL,
    days integer DEFAULT 30 NOT NULL,
    mib integer DEFAULT 32 NOT NULL,
    trimmed timestamp with time zone,
    CONSTRAINT event_policy_days_check CHECK (((days >= 1) AND (days <= 365))),
    CONSTRAINT event_policy_mib_check CHECK (((mib >= 1) AND (mib <= 1024))),
    CONSTRAINT event_policy_singleton_check CHECK (singleton),
    CONSTRAINT event_policy_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.favorite (
    kind text NOT NULL,
    identity text NOT NULL,
    name text NOT NULL,
    item_id uuid,
    added timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT favorite_kind_check CHECK ((kind = ANY (ARRAY['work'::text, 'person'::text, 'character'::text]))),
    CONSTRAINT favorite_pkey PRIMARY KEY (kind, identity)
);

CREATE TABLE mymedia.favorite_clock (
    kind text NOT NULL,
    identity text NOT NULL,
    operated_at timestamp with time zone NOT NULL,
    CONSTRAINT favorite_clock_pkey PRIMARY KEY (kind, identity)
);

CREATE TABLE mymedia.file_digest (
    item_id uuid NOT NULL,
    fingerprint text NOT NULL,
    digest text NOT NULL,
    links bigint NOT NULL,
    allocated bigint,
    CONSTRAINT file_digest_pkey PRIMARY KEY (item_id)
);

CREATE TABLE mymedia.file_plan (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    library_id uuid NOT NULL,
    created timestamp with time zone DEFAULT now() NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    status text DEFAULT 'preview'::text NOT NULL,
    message text DEFAULT ''::text NOT NULL,
    undo_of uuid,
    file_count integer,
    completed_count integer DEFAULT 0,
    action text,
    plan_roots text[],
    plan_scope text,
    target_root integer,
    intent_action text,
    track_number numeric,
    delete_subscriptions boolean,
    required_roots text[] NOT NULL,
    CONSTRAINT file_plan_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.guide_episode_property (
    provider text NOT NULL,
    external_id text NOT NULL,
    language text NOT NULL,
    mapping text NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT guide_episode_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT guide_episode_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT guide_episode_property_pkey PRIMARY KEY (provider, external_id, language, mapping, "position", ordinal)
);

CREATE TABLE mymedia.harvest (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    batch uuid NOT NULL,
    library uuid NOT NULL,
    status text DEFAULT 'queued'::text NOT NULL,
    output text DEFAULT ''::text NOT NULL,
    before_pause text,
    note text DEFAULT ''::text NOT NULL,
    claim uuid,
    due timestamp with time zone DEFAULT now() NOT NULL,
    failures integer DEFAULT 0 NOT NULL,
    created timestamp with time zone DEFAULT now() NOT NULL,
    finished timestamp with time zone,
    applied timestamp with time zone,
    search_query text,
    media_kind text,
    release_year integer,
    confirmed boolean,
    source_files text[],
    work_id text,
    request_provider text,
    external text,
    request_languages text[],
    ai boolean,
    has_export boolean,
    export_metadata boolean,
    export_raw boolean,
    export_nfo boolean,
    export_poster boolean,
    export_backdrop boolean,
    export_stills boolean,
    export_portraits text[],
    export_synopsis boolean,
    export_ratings boolean,
    export_credits boolean,
    export_episodes boolean,
    export_prefix text,
    export_directory text,
    CONSTRAINT harvest_status_check CHECK ((status = ANY (ARRAY['queued'::text, 'running'::text, 'review'::text, 'done'::text, 'failed'::text, 'paused'::text, 'cancelled'::text]))),
    CONSTRAINT harvest_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.harvest_chapter (
    job_id uuid NOT NULL,
    source_position integer NOT NULL,
    "position" integer NOT NULL,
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
    CONSTRAINT harvest_chapter_position_check CHECK (("position" > 0)),
    CONSTRAINT harvest_chapter_pkey PRIMARY KEY (job_id, source_position, "position")
);

CREATE TABLE mymedia.harvest_choice (
    job_id uuid NOT NULL,
    "position" integer NOT NULL,
    provider text,
    id text,
    title text,
    original_title text,
    match_titles text[],
    year integer,
    original_languages text[],
    cover_url text,
    CONSTRAINT harvest_choice_position_check CHECK (("position" > 0)),
    CONSTRAINT harvest_choice_pkey PRIMARY KEY (job_id, "position")
);

CREATE TABLE mymedia.harvest_record (
    job_id uuid NOT NULL,
    schema_version integer,
    media_type text,
    query text,
    metadata_languages text[],
    source_files text[],
    identity_provider text,
    identity_id text,
    has_identity boolean,
    has_sources boolean,
    CONSTRAINT harvest_record_pkey PRIMARY KEY (job_id)
);

CREATE TABLE mymedia.harvest_selection (
    job_id uuid NOT NULL,
    "position" integer NOT NULL,
    item_id uuid,
    revision text,
    CONSTRAINT harvest_selection_position_check CHECK (("position" > 0)),
    CONSTRAINT harvest_selection_pkey PRIMARY KEY (job_id, "position")
);

CREATE TABLE mymedia.harvest_snapshot (
    job_id uuid NOT NULL,
    "position" integer NOT NULL,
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
    CONSTRAINT harvest_snapshot_position_check CHECK (("position" >= 0)),
    CONSTRAINT harvest_snapshot_pkey PRIMARY KEY (job_id, "position")
);

CREATE TABLE mymedia.hidden_work (
    library_id uuid NOT NULL,
    identity text NOT NULL,
    title text NOT NULL,
    added timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT hidden_work_pkey PRIMARY KEY (identity)
);

CREATE TABLE mymedia.intent_property (
    id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT intent_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT intent_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT intent_property_pkey PRIMARY KEY (id, ordinal)
);

CREATE TABLE mymedia.job_duration (
    kind text NOT NULL,
    seconds double precision NOT NULL,
    CONSTRAINT job_duration_pkey PRIMARY KEY (kind)
);

CREATE TABLE mymedia.library_property (
    id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT library_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT library_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT library_property_pkey PRIMARY KEY (id, ordinal)
);

CREATE TABLE mymedia.maintenance (
    singleton boolean DEFAULT true NOT NULL,
    ordered boolean DEFAULT false NOT NULL,
    sync_due timestamp with time zone DEFAULT now() NOT NULL,
    ratings_due timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT maintenance_singleton_check CHECK (singleton),
    CONSTRAINT maintenance_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.manifest_property (
    id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT manifest_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT manifest_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT manifest_property_pkey PRIMARY KEY (id, ordinal)
);

CREATE TABLE mymedia.media (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    library_id uuid NOT NULL,
    CONSTRAINT media_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.media_file (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    edition_id uuid NOT NULL,
    path text NOT NULL,
    CONSTRAINT media_file_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.media_sample (
    item_id uuid NOT NULL,
    library_id uuid NOT NULL,
    fingerprint text NOT NULL,
    duration double precision NOT NULL,
    CONSTRAINT media_sample_pkey PRIMARY KEY (item_id)
);

CREATE TABLE mymedia.metadata_response (
    digest text NOT NULL,
    expires timestamp with time zone NOT NULL,
    CONSTRAINT metadata_response_pkey PRIMARY KEY (digest)
);

CREATE TABLE mymedia.metadata_response_property (
    digest text NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT metadata_response_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT metadata_response_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT metadata_response_property_pkey PRIMARY KEY (digest, ordinal)
);

CREATE TABLE mymedia.notice (
    id bigserial NOT NULL,
    created timestamp with time zone DEFAULT now() NOT NULL,
    category text NOT NULL,
    library text NOT NULL,
    reason text NOT NULL,
    attempts integer DEFAULT 0 NOT NULL,
    due timestamp with time zone DEFAULT now(),
    status text DEFAULT '等待'::text NOT NULL,
    error text DEFAULT ''::text NOT NULL,
    CONSTRAINT notice_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.organize_attempt (
    item_id uuid NOT NULL,
    fingerprint text NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    result text NOT NULL,
    CONSTRAINT organize_attempt_pkey PRIMARY KEY (item_id, fingerprint)
);

CREATE TABLE mymedia.organize_rule (
    library_id uuid NOT NULL,
    source text NOT NULL,
    target text NOT NULL,
    action text NOT NULL,
    since timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT organize_rule_action_check CHECK ((action = ANY (ARRAY['copy'::text, 'link'::text]))),
    CONSTRAINT organize_rule_check CHECK ((target <> source)),
    CONSTRAINT organize_rule_pkey PRIMARY KEY (library_id)
);

CREATE TABLE mymedia.outbox (
    event_id uuid NOT NULL,
    object_id uuid NOT NULL,
    revision bigint NOT NULL,
    operation text NOT NULL,
    queued_at timestamp with time zone DEFAULT clock_timestamp() NOT NULL,
    published bigint,
    CONSTRAINT outbox_operation_check CHECK ((operation = ANY (ARRAY['upsert'::text, 'delete'::text]))),
    CONSTRAINT outbox_published_check CHECK ((published > 0)),
    CONSTRAINT outbox_revision_check CHECK ((revision > 0)),
    CONSTRAINT outbox_object_id_revision_key UNIQUE (object_id, revision),
    CONSTRAINT outbox_pkey PRIMARY KEY (event_id),
    CONSTRAINT outbox_published_key UNIQUE (published)
);

CREATE TABLE mymedia.plan_path (
    plan_id uuid NOT NULL,
    "position" integer NOT NULL,
    path text NOT NULL,
    target text,
    target_present boolean NOT NULL,
    item uuid,
    stamp text,
    bytes numeric,
    allocated numeric,
    links numeric,
    destination_path text,
    destination_device numeric,
    destination_inode numeric,
    track_video text,
    track_stamp text,
    stream text,
    format text,
    convert_text boolean,
    CONSTRAINT plan_path_position_check CHECK (("position" > 0)),
    CONSTRAINT plan_path_pkey PRIMARY KEY (plan_id, "position")
);

CREATE TABLE mymedia.plan_path_property (
    plan_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT plan_path_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT plan_path_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT plan_path_property_pkey PRIMARY KEY (plan_id, "position", ordinal)
);

CREATE TABLE mymedia.plan_receipt (
    plan_id uuid NOT NULL,
    "position" integer NOT NULL,
    path text NOT NULL,
    target text,
    target_present boolean NOT NULL,
    item uuid,
    stamp text,
    bytes numeric,
    allocated numeric,
    links numeric,
    destination_path text,
    destination_device numeric,
    destination_inode numeric,
    track_video text,
    track_stamp text,
    stream text,
    format text,
    convert_text boolean,
    CONSTRAINT plan_receipt_position_check CHECK (("position" > 0)),
    CONSTRAINT plan_receipt_pkey PRIMARY KEY (plan_id, "position")
);

CREATE TABLE mymedia.plan_receipt_property (
    plan_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT plan_receipt_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT plan_receipt_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT plan_receipt_property_pkey PRIMARY KEY (plan_id, "position", ordinal)
);

CREATE TABLE mymedia.plan_selection (
    plan_id uuid NOT NULL,
    "position" integer NOT NULL,
    item_id uuid,
    revision bigint,
    CONSTRAINT plan_selection_position_check CHECK (("position" > 0)),
    CONSTRAINT plan_selection_pkey PRIMARY KEY (plan_id, "position")
);

CREATE TABLE mymedia.plan_subscription_item (
    plan_id uuid NOT NULL,
    "position" integer NOT NULL,
    key text,
    label text,
    kind text,
    title text,
    ref text,
    bgm text,
    year text,
    season numeric,
    CONSTRAINT plan_subscription_item_position_check CHECK (("position" > 0)),
    CONSTRAINT plan_subscription_item_pkey PRIMARY KEY (plan_id, "position")
);

CREATE TABLE mymedia.play_session (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    file_id uuid NOT NULL,
    started_at timestamp with time zone DEFAULT now() NOT NULL,
    item_id uuid,
    watch_key text,
    device text DEFAULT ''::text NOT NULL,
    duration double precision DEFAULT 0 NOT NULL,
    "position" double precision DEFAULT 0 NOT NULL,
    elapsed double precision DEFAULT 0 NOT NULL,
    sequence bigint DEFAULT 0 NOT NULL,
    watched boolean DEFAULT false NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    speed double precision DEFAULT 1 NOT NULL,
    audio text DEFAULT ''::text NOT NULL,
    subtitle text DEFAULT ''::text NOT NULL,
    hidden boolean DEFAULT false NOT NULL,
    CONSTRAINT play_session_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.playlist (
    id uuid NOT NULL,
    title text NOT NULL,
    summary text NOT NULL,
    cover_id uuid,
    items uuid[] NOT NULL,
    pinned boolean NOT NULL,
    current_id uuid,
    revision integer DEFAULT 1 NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    deleted boolean DEFAULT false NOT NULL,
    CONSTRAINT playlist_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.preferred_version (
    item_id uuid NOT NULL,
    device text NOT NULL,
    chosen timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT preferred_version_pkey PRIMARY KEY (item_id, device)
);

CREATE TABLE mymedia.probe_property (
    item_id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT probe_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT probe_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT probe_property_pkey PRIMARY KEY (item_id, ordinal)
);

CREATE TABLE mymedia.publish_state (
    singleton boolean DEFAULT true NOT NULL,
    watermark bigint DEFAULT 0 NOT NULL,
    CONSTRAINT publish_state_singleton_check CHECK (singleton),
    CONSTRAINT publish_state_watermark_check CHECK ((watermark >= 0)),
    CONSTRAINT publish_state_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.read_revision (
    writer integer NOT NULL,
    revision bigint NOT NULL,
    CONSTRAINT read_revision_pkey PRIMARY KEY (writer)
);

CREATE TABLE mymedia.record_property (
    job_id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT record_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT record_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT record_property_pkey PRIMARY KEY (job_id, ordinal)
);

CREATE TABLE mymedia.rejection_property (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT rejection_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT rejection_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT rejection_property_pkey PRIMARY KEY (item_id, "position", ordinal)
);

CREATE TABLE mymedia.request_property (
    id uuid NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT request_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT request_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT request_property_pkey PRIMARY KEY (id, ordinal)
);

CREATE TABLE mymedia.reserved_rejection (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    source text,
    reason text,
    CONSTRAINT reserved_rejection_position_check CHECK (("position" > 0)),
    CONSTRAINT reserved_rejection_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.resume (
    watch_key text NOT NULL,
    item_id uuid NOT NULL,
    session uuid,
    started timestamp with time zone NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    "position" double precision DEFAULT 0 NOT NULL,
    watched boolean DEFAULT false NOT NULL,
    speed double precision DEFAULT 1 NOT NULL,
    audio text DEFAULT ''::text NOT NULL,
    subtitle text DEFAULT ''::text NOT NULL,
    dismissed timestamp with time zone,
    CONSTRAINT resume_pkey PRIMARY KEY (watch_key)
);

CREATE TABLE mymedia.sample_match (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    peer_id uuid NOT NULL,
    fingerprint text NOT NULL,
    CONSTRAINT sample_match_position_check CHECK (("position" > 0)),
    CONSTRAINT sample_match_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.sample_slice (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    video numeric[],
    audio numeric[],
    CONSTRAINT sample_slice_position_check CHECK (("position" > 0)),
    CONSTRAINT sample_slice_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.sample_slice_property (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT sample_slice_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT sample_slice_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT sample_slice_property_pkey PRIMARY KEY (item_id, "position", ordinal)
);

CREATE TABLE mymedia.scan (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    library_id uuid NOT NULL,
    status text DEFAULT 'queued'::text NOT NULL,
    priority integer DEFAULT 0 NOT NULL,
    files integer DEFAULT 0 NOT NULL,
    reason text DEFAULT ''::text NOT NULL,
    attempts integer DEFAULT 0 NOT NULL,
    lease uuid,
    expires timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    retry_at timestamp with time zone,
    retries integer DEFAULT 0 NOT NULL,
    depends_on uuid,
    trigger_kind text DEFAULT 'initial'::text NOT NULL,
    completed_roots integer DEFAULT 0 NOT NULL,
    checkpoint_files integer DEFAULT 0 NOT NULL,
    speed double precision DEFAULT 0 NOT NULL,
    expected integer DEFAULT 0 NOT NULL,
    CONSTRAINT scan_retries_check CHECK ((retries >= 0)),
    CONSTRAINT scan_status_check CHECK ((status = ANY (ARRAY['queued'::text, 'running'::text, 'paused'::text, 'failed'::text, 'completed'::text, 'cancelled'::text]))),
    CONSTRAINT scan_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.schema_version (
    singleton boolean DEFAULT true NOT NULL,
    version integer NOT NULL,
    CONSTRAINT schema_version_singleton_check CHECK (singleton),
    CONSTRAINT schema_version_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.segment_analysis (
    item_id uuid NOT NULL,
    version text NOT NULL,
    peer_id uuid NOT NULL,
    peer_version text NOT NULL,
    status text NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    lease uuid,
    priority integer DEFAULT 0 NOT NULL,
    control uuid DEFAULT gen_random_uuid() NOT NULL,
    started timestamp with time zone,
    progress double precision DEFAULT 0 NOT NULL,
    retry_at timestamp with time zone,
    failures integer DEFAULT 0 NOT NULL,
    previous_id uuid,
    previous_version text,
    next_id uuid,
    next_version text,
    CONSTRAINT segment_analysis_priority_check CHECK (((priority >= '-10'::integer) AND (priority <= 10))),
    CONSTRAINT segment_analysis_status_check CHECK ((status = ANY (ARRAY['queued'::text, 'running'::text, 'paused'::text, 'cancelled'::text, 'done'::text, 'failed'::text]))),
    CONSTRAINT segment_analysis_pkey PRIMARY KEY (item_id)
);

CREATE TABLE mymedia.segment_candidate (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    kind text NOT NULL,
    starts double precision,
    ends double precision,
    theme boolean,
    bounded boolean,
    manual_only boolean,
    protected_from double precision,
    reference uuid,
    reference_version text,
    reference_episode text,
    CONSTRAINT segment_candidate_position_check CHECK (("position" > 0)),
    CONSTRAINT segment_candidate_pkey PRIMARY KEY (item_id, "position")
);

CREATE TABLE mymedia.services (
    provider text NOT NULL,
    endpoint text NOT NULL,
    username text NOT NULL,
    secret text NOT NULL,
    CONSTRAINT services_pkey PRIMARY KEY (provider)
);

CREATE TABLE mymedia.settings (
    singleton boolean DEFAULT true NOT NULL,
    server_name text NOT NULL,
    cache_gib integer NOT NULL,
    scan_limit integer DEFAULT 1 NOT NULL,
    opening text DEFAULT 'first'::text NOT NULL,
    ending text DEFAULT 'first'::text NOT NULL,
    playback_cache_mode text DEFAULT 'memory'::text NOT NULL,
    playback_cache_mib integer DEFAULT 1024 NOT NULL,
    completion_mode text DEFAULT 'next'::text NOT NULL,
    subtitle_mode text DEFAULT 'zh'::text NOT NULL,
    CONSTRAINT settings_cache_gib_check CHECK (((cache_gib >= 1) AND (cache_gib <= 65536))),
    CONSTRAINT settings_completion_mode_check CHECK ((completion_mode = ANY (ARRAY['next'::text, 'stop'::text, 'exit'::text, 'one'::text, 'loop'::text, 'shuffle'::text]))),
    CONSTRAINT settings_ending_check CHECK ((ending = ANY (ARRAY['off'::text, 'manual'::text, 'auto'::text, 'first'::text]))),
    CONSTRAINT settings_opening_check CHECK ((opening = ANY (ARRAY['off'::text, 'manual'::text, 'auto'::text, 'first'::text]))),
    CONSTRAINT settings_playback_cache_mib_check CHECK (((playback_cache_mib >= 16) AND (playback_cache_mib <= 2048))),
    CONSTRAINT settings_playback_cache_mode_check CHECK ((playback_cache_mode = ANY (ARRAY['memory'::text, 'disk'::text, 'hybrid'::text]))),
    CONSTRAINT settings_scan_limit_check CHECK (((scan_limit >= 1) AND (scan_limit <= 4))),
    CONSTRAINT settings_singleton_check CHECK (singleton),
    CONSTRAINT settings_subtitle_mode_check CHECK ((subtitle_mode = ANY (ARRAY['zh'::text, 'off'::text]))),
    CONSTRAINT settings_pkey PRIMARY KEY (singleton)
);

CREATE TABLE mymedia.short_file (
    library_id uuid NOT NULL,
    root text NOT NULL,
    path text NOT NULL,
    fingerprint text NOT NULL,
    CONSTRAINT short_file_pkey PRIMARY KEY (library_id, path)
);

CREATE TABLE mymedia.skip_mark (
    item_id uuid NOT NULL,
    version text NOT NULL,
    kind text NOT NULL,
    suppressed boolean NOT NULL,
    starts double precision,
    ends double precision,
    locked boolean,
    source text,
    manual_only boolean,
    CONSTRAINT skip_mark_check CHECK ((suppressed OR ((starts IS NOT NULL) AND (starts >= (0)::double precision) AND (ends IS NOT NULL) AND (ends > starts)))),
    CONSTRAINT skip_mark_pkey PRIMARY KEY (item_id, version, kind)
);

CREATE TABLE mymedia.skip_policy (
    library_id uuid NOT NULL,
    series text NOT NULL,
    year text NOT NULL,
    revision bigint NOT NULL,
    opening text NOT NULL,
    ending text NOT NULL,
    CONSTRAINT skip_policy_pkey PRIMARY KEY (library_id, series, year)
);

CREATE TABLE mymedia.subject_target_property (
    bangumi integer NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT subject_target_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT subject_target_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT subject_target_property_pkey PRIMARY KEY (bangumi, "position", ordinal)
);

CREATE TABLE mymedia.subtitle_job (
    item_id uuid NOT NULL,
    version text NOT NULL,
    review boolean DEFAULT false NOT NULL,
    status text NOT NULL,
    updated timestamp with time zone DEFAULT now() NOT NULL,
    lease uuid,
    attempt integer DEFAULT 0 NOT NULL,
    stage text DEFAULT ''::text NOT NULL,
    digest text,
    detail text DEFAULT ''::text NOT NULL,
    priority integer DEFAULT 0 NOT NULL,
    control uuid DEFAULT gen_random_uuid() NOT NULL,
    started timestamp with time zone,
    progress double precision DEFAULT 0 NOT NULL,
    retry_at timestamp with time zone,
    failures integer DEFAULT 0 NOT NULL,
    review_version smallint DEFAULT 0 NOT NULL,
    auto_fill boolean DEFAULT false NOT NULL,
    language text DEFAULT ''::text NOT NULL,
    timing_source text,
    archive_identity text,
    CONSTRAINT subtitle_job_archive_identity_check CHECK (((archive_identity IS NULL) OR (archive_identity ~ '^[0-9a-f]{64}$'::text))),
    CONSTRAINT subtitle_job_priority_check CHECK (((priority >= '-10'::integer) AND (priority <= 10))),
    CONSTRAINT subtitle_job_status_check CHECK ((status = ANY (ARRAY['queued'::text, 'running'::text, 'paused'::text, 'cancelled'::text, 'done'::text, 'failed'::text]))),
    CONSTRAINT subtitle_job_timing_source_check CHECK (((timing_source IS NULL) OR (timing_source ~ '^[0-9a-f]{64}$'::text))),
    CONSTRAINT subtitle_job_pkey PRIMARY KEY (item_id)
);

CREATE TABLE mymedia.subtitle_rejected_source (
    item_id uuid NOT NULL,
    source text NOT NULL,
    reason text NOT NULL,
    CONSTRAINT subtitle_rejected_source_pkey PRIMARY KEY (item_id, source)
);

CREATE TABLE mymedia.sync_log (
    id bigserial NOT NULL,
    created timestamp with time zone DEFAULT now() NOT NULL,
    source text NOT NULL,
    result text NOT NULL,
    revision text,
    CONSTRAINT sync_log_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.track_property (
    item_id uuid NOT NULL,
    "position" integer NOT NULL,
    ordinal integer NOT NULL,
    path text[] NOT NULL,
    kind text NOT NULL,
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CONSTRAINT track_property_kind_check CHECK ((kind = ANY (ARRAY['string'::text, 'boolean'::text, 'number'::text, 'object'::text, 'array'::text, 'null'::text]))),
    CONSTRAINT track_property_ordinal_check CHECK ((ordinal > 0)),
    CONSTRAINT track_property_pkey PRIMARY KEY (item_id, "position", ordinal)
);

CREATE TABLE mymedia.upgrade_log (
    id bigint GENERATED ALWAYS AS IDENTITY,
    previous integer NOT NULL,
    target integer NOT NULL,
    build text NOT NULL,
    started timestamp with time zone DEFAULT transaction_timestamp() NOT NULL,
    finished timestamp with time zone DEFAULT clock_timestamp() NOT NULL,
    CONSTRAINT upgrade_log_pkey PRIMARY KEY (id)
);

CREATE TABLE mymedia.work_limit (
    kind text NOT NULL,
    slots integer DEFAULT 1 NOT NULL,
    cooldown integer DEFAULT 0 NOT NULL,
    revision bigint DEFAULT 0 NOT NULL,
    idle boolean DEFAULT true NOT NULL,
    retries integer DEFAULT 0 NOT NULL,
    delay integer DEFAULT 60 NOT NULL,
    cron text DEFAULT ''::text NOT NULL,
    minutes integer DEFAULT 60 NOT NULL,
    due timestamp with time zone,
    opened_until timestamp with time zone,
    CONSTRAINT work_limit_cooldown_check CHECK (((cooldown >= 0) AND (cooldown <= 3600))),
    CONSTRAINT work_limit_delay_check CHECK (((delay >= 5) AND (delay <= 3600))),
    CONSTRAINT work_limit_minutes_check CHECK (((minutes >= 1) AND (minutes <= 1440))),
    CONSTRAINT work_limit_retries_check CHECK (((retries >= 0) AND (retries <= 5))),
    CONSTRAINT work_limit_slots_check CHECK (((slots >= 0) AND (slots <= 4))),
    CONSTRAINT work_limit_pkey PRIMARY KEY (kind)
);

-- Functions used by views and indexes

CREATE FUNCTION mymedia.name_key(v text) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    AS $$
 SELECT regexp_replace(lower(normalize(coalesce(v,''),NFKC)), '[[:space:]_.·-]+','','g')
$$;

CREATE FUNCTION mymedia.iso_day(v text) RETURNS date
    LANGUAGE plpgsql IMMUTABLE STRICT
    AS $_$
BEGIN
    IF v ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' THEN RETURN v::date; END IF;
    RETURN NULL;
EXCEPTION WHEN datetime_field_overflow OR invalid_datetime_format THEN RETURN NULL;
END $_$;

CREATE FUNCTION mymedia.watch_key(lib uuid, path text) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT
    AS $_$
 SELECT lib::text || '/' || regexp_replace(
   regexp_replace(path, '\.[^./]+$', ''),
   '[ ._-]+(4320p|2160p|1080p|720p|480p|4k|8k|hdr(10)?|sdr|hevc|av1|[hx]26[45])(?=[ ._-]|$)', '', 'gi')
$_$;

CREATE FUNCTION mymedia.cut_key(lib uuid, path text, manual_cut uuid) RETURNS text
    LANGUAGE sql IMMUTABLE
    AS $$
 SELECT coalesce('cut:'||manual_cut::text,mymedia.watch_key(lib,path))
$$;

CREATE FUNCTION mymedia.work_key(lib uuid, series text, year text, item uuid) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT
    AS $$
 SELECT lib::text||'/'||CASE WHEN series='' THEN item::text ELSE md5(series||'/'||year) END
$$;

CREATE FUNCTION mymedia.catalog_names(series text, title text, original text, release text, aliases text, other text) RETURNS text[]
    LANGUAGE plpgsql IMMUTABLE PARALLEL SAFE
    AS $$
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

CREATE FUNCTION mymedia.catalog_subject(provider text, external_id text, bangumi text) RETURNS text
    LANGUAGE sql IMMUTABLE
    AS $$
    SELECT nullif(CASE WHEN provider='bangumi' THEN external_id ELSE bangumi END,'')
$$;

-- Views in dependency order

CREATE VIEW mymedia.related_anime AS SELECT subject,id,title,relation FROM mymedia.anime_relation;

CREATE VIEW mymedia.anime_links AS
 SELECT DISTINCT ON (subject,id) subject,id,relation FROM (
 SELECT subject,id,relation,0 AS priority FROM mymedia.related_anime
 UNION ALL
 SELECT id,subject,CASE relation WHEN '前传' THEN '续作' WHEN '续作' THEN '前传' ELSE '关联作品' END,1
 FROM mymedia.related_anime
 ) links ORDER BY subject,id,priority;

CREATE VIEW mymedia.subject_mapping AS
SELECT a.bangumi, t.kind AS target_kind,t.tmdb_id,t.season AS target_season,t.episode AS target_episode
FROM mymedia.anime_subject a
LEFT JOIN mymedia.subject_target t ON a.bangumi=t.bangumi AND t.position=1
AND NOT EXISTS(SELECT FROM mymedia.subject_target b WHERE b.bangumi=a.bangumi AND b.position=2);

CREATE VIEW mymedia.anime_quarters AS
SELECT a.*,date_trunc('quarter',a.premiere::timestamp)::date AS quarter_start,
 (SELECT count(*)::int FROM mymedia.anime_broadcast b WHERE b.subject=a.subject) listed,
 m.target_kind,m.tmdb_id,m.target_season,m.target_episode
FROM mymedia.anime_catalog a LEFT JOIN mymedia.subject_mapping m ON m.bangumi=a.subject
WHERE a.premiere IS NOT NULL;

CREATE VIEW mymedia.catalog AS SELECT * FROM mymedia.catalog_item;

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
FROM mymedia.catalog_item WHERE NOT removed;

CREATE VIEW mymedia.episode_mapping AS
SELECT a.bangumi_episode, a.bangumi,t.kind AS target_kind,t.tmdb_id,t.season AS target_season,t.episode AS target_episode
FROM mymedia.anime_episode a
LEFT JOIN mymedia.episode_target t ON a.bangumi_episode=t.bangumi_episode AND t.position=1
AND NOT EXISTS(SELECT FROM mymedia.episode_target b WHERE b.bangumi_episode=a.bangumi_episode AND b.position=2);

CREATE VIEW mymedia.inventory_card AS
SELECT library_id,series,year,coalesce(mapped.mapped_season::text,season) season,coalesce(mapped.mapped_episode::text,episode) episode,
tag,provider,external_id,mapping,held,missing_since,broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
        SELECT coalesce(i.verified_season,e.target_season) mapped_season,coalesce(i.verified_episode,e.target_episode) mapped_episode FROM mymedia.anime_identification i LEFT JOIN mymedia.episode_mapping e USING(bangumi_episode)
        JOIN mymedia.catalog_item c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
        WHERE i.item_id=card.id AND card.mapping='' AND card.provider='tmdb' AND ((i.bangumi_episode IS NULL AND i.verified_tmdb_id::text=card.external_id) OR (e.tmdb_id IS NOT NULL
        AND e.target_kind='tv' AND e.tmdb_id::text=card.external_id AND (i.verified_tmdb_id IS NULL OR (i.verified_kind IS NOT DISTINCT FROM e.target_kind AND i.verified_tmdb_id IS NOT DISTINCT FROM e.tmdb_id AND i.verified_season IS NOT DISTINCT FROM e.target_season AND i.verified_episode IS NOT DISTINCT FROM e.target_episode)))) AND coalesce(card.tag,c.meta_tmdb_hint,card.external_id)=card.external_id AND c.episode_air_date=i.air
      ) mapped ON true;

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

CREATE VIEW mymedia.metadata_queue AS
    SELECT id AS item_id, refresh_priority AS priority,refresh_failures AS failures,
        md5(concat_ws(':',id,revision,claim,refresh_at,refresh_hold,refresh_priority))::uuid AS control,
        coalesce(refresh_hold, CASE WHEN claim IS NOT NULL THEN 'running'
          WHEN refresh_at<=now() THEN 'queued'
          WHEN refresh_failures>0 AND refresh_at IS NULL THEN 'failed'
          WHEN refresh_failures>0 THEN 'queued' ELSE 'done' END) AS status,
        coalesce(CASE WHEN claim IS NOT NULL THEN claimed_until-interval '2 minutes' END,
                 CASE WHEN refresh_at<=now() THEN refresh_at END,refreshed_at,changed_at) AS updated,
        CASE WHEN claim IS NOT NULL THEN claimed_until-interval '2 minutes' END AS started,
        CASE WHEN refresh_failures>0 THEN refresh_at END AS retry_at,note
    FROM mymedia.catalog_item WHERE NOT removed AND problem='' AND missing_since IS NULL
       AND (refresh_at<=now() OR refresh_hold IS NOT NULL OR refreshed_at IS NOT NULL);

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

-- Scheduling, search and trigger functions

CREATE FUNCTION mymedia.capture_background_event() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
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

CREATE FUNCTION mymedia.capture_event() RETURNS trigger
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

CREATE FUNCTION mymedia.catalog_changed() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE edition uuid;
BEGIN
 IF TG_OP='INSERT' THEN
   INSERT INTO mymedia.media(id,library_id) VALUES(NEW.id,NEW.library_id);
   INSERT INTO mymedia.edition(media_id) VALUES(NEW.id) RETURNING id INTO edition;
   INSERT INTO mymedia.media_file(edition_id,path) VALUES(edition,NEW.path);
 ELSIF NEW.revision=OLD.revision THEN
   RETURN NEW;
 END IF;
 INSERT INTO mymedia.outbox(event_id,object_id,revision,operation)
 VALUES(gen_random_uuid(),NEW.id,NEW.revision,CASE WHEN NEW.removed THEN 'delete' ELSE 'upsert' END);
 IF NEW.note<>'' THEN
   INSERT INTO mymedia.catalog_log(item_id,message) VALUES(NEW.id,NEW.note);
 END IF;
 RETURN NEW;
END $$;

CREATE FUNCTION mymedia.clear_findings() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    DELETE FROM mymedia.deep_finding WHERE item_id=NEW.item_id;
    RETURN NULL;
END $$;

CREATE FUNCTION mymedia.clear_receipt() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    DELETE FROM mymedia.subtitle_rejected_source WHERE item_id=NEW.id;
    DELETE FROM mymedia.probe_property WHERE item_id=NEW.id AND path[1]='generatedSubtitle';
    RETURN NULL;
END $$;

CREATE FUNCTION mymedia.clear_segment_candidates() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    DELETE FROM mymedia.segment_candidate WHERE item_id=NEW.item_id;
    RETURN NEW;
END $$;

CREATE FUNCTION mymedia.dependencies_ready(item uuid, task text) RETURNS boolean
    LANGUAGE sql STABLE
    AS $$
 SELECT NOT ordered OR (
 NOT EXISTS(SELECT FROM mymedia.metadata_queue WHERE item_id=item AND status IN ('running','queued','paused','failed'))
 AND (task='subtitle' OR NOT EXISTS(SELECT FROM mymedia.subtitle_job WHERE item_id=item AND status IN ('running','queued','paused','failed')))
 AND (task<>'deep' OR NOT EXISTS(SELECT FROM mymedia.segment_analysis WHERE item_id=item AND status IN ('running','queued','paused','failed'))))
 FROM mymedia.maintenance
$$;

CREATE FUNCTION mymedia.in_window(category text) RETURNS boolean
    LANGUAGE sql STABLE
    AS $$
 SELECT cron='' OR coalesce(opened_until>now(),false) FROM mymedia.work_limit WHERE kind=category
$$;

CREATE FUNCTION mymedia.invalidate_reads() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF current_setting('mymedia.reads_dirty', true) IS DISTINCT FROM 'yes' THEN
        INSERT INTO mymedia.read_revision VALUES (pg_backend_pid(), txid_current())
        ON CONFLICT (writer) DO UPDATE SET revision = excluded.revision;
        PERFORM set_config('mymedia.reads_dirty', 'yes', true);
    END IF;
    RETURN NULL;
END $$;

CREATE FUNCTION mymedia.keep_hidden() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
 IF NOT NEW.removed AND EXISTS(SELECT 1 FROM mymedia.hidden_work
   WHERE identity=mymedia.work_key(NEW.library_id,NEW.series,NEW.year,NEW.id)) THEN
   NEW.removed:=true;
   NEW.refresh_at:=NULL;
 END IF;
 RETURN NEW;
END $$;

CREATE FUNCTION mymedia.log_root_state() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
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

CREATE FUNCTION mymedia.observe_duration() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE duration float8;
BEGIN
 IF TG_ARGV[0]='metadata' THEN
   duration:=extract(epoch FROM clock_timestamp()-OLD.claimed_until)+120;
 ELSE
   duration:=extract(epoch FROM clock_timestamp()-OLD.started);
 END IF;
 IF duration BETWEEN 0.01 AND 86400 THEN
   INSERT INTO mymedia.job_duration VALUES(TG_ARGV[0],duration)
   ON CONFLICT(kind) DO UPDATE SET seconds=0.8*mymedia.job_duration.seconds+0.2*excluded.seconds;
 END IF;
 RETURN NULL;
END $$;

CREATE FUNCTION mymedia.publish_batch(batch_limit integer) RETURNS bigint
    LANGUAGE plpgsql
    AS $$
DECLARE
    last_seq bigint;
    affected bigint;
BEGIN
    IF batch_limit IS NULL OR batch_limit NOT BETWEEN 1 AND 1000 THEN
        RAISE EXCEPTION 'batch size must be between 1 and 1000';
    END IF;
    SELECT watermark INTO STRICT last_seq FROM mymedia.publish_state WHERE singleton FOR UPDATE;
    WITH pending AS (
        SELECT event_id,queued_at FROM mymedia.outbox
        WHERE published IS NULL ORDER BY queued_at,event_id LIMIT batch_limit
    ), numbered AS (
        SELECT event_id,row_number() OVER (ORDER BY queued_at,event_id) AS seq FROM pending
    )
    UPDATE mymedia.outbox o SET published = last_seq+n.seq
    FROM numbered n WHERE o.event_id=n.event_id;
    GET DIAGNOSTICS affected = ROW_COUNT;
    IF affected > 0 THEN
        UPDATE mymedia.publish_state SET watermark=last_seq+affected WHERE singleton;
    END IF;
    RETURN last_seq+affected;
END $$;

CREATE FUNCTION mymedia.queue_notice() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE lib text; event text; msg text;
BEGIN
 IF TG_TABLE_NAME='scan' THEN
   SELECT name,CASE WHEN NEW.status='failed' THEN '扫描失败，详情见扫描任务'
    WHEN cardinality(unavailable)>0 THEN '已跳过离线目录，已扫描 '||NEW.files||' 个文件'
    ELSE '扫描完成，共 '||NEW.files||' 个文件' END INTO lib,msg FROM mymedia.library WHERE id=NEW.library_id;
   event:=CASE WHEN NEW.status='failed' THEN '扫描失败' WHEN msg LIKE '已跳过%' THEN '部分扫描' ELSE '扫描完成' END;
 ELSIF TG_TABLE_NAME='catalog_item' THEN
   SELECT name INTO lib FROM mymedia.library WHERE id=NEW.library_id;
   event:=CASE WHEN NEW.note='未找到唯一匹配' THEN '未匹配' WHEN NEW.note LIKE '%映射%' THEN '映射冲突' ELSE '元数据采集失败' END;
   msg:=left(split_part(NEW.note,'，次日',1),240);
 ELSE
   SELECT l.name INTO lib FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id WHERE c.id=NEW.item_id;
   event:=CASE WHEN TG_TABLE_NAME='subtitle_job' THEN '字幕处理失败' ELSE '深度检查异常' END;
   msg:=CASE WHEN NEW.status='failed' THEN '任务执行失败' ELSE '发现异常，请查看深度检查记录' END;
 END IF;
 IF lib IS NOT NULL THEN
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES(event,lib,msg,now()+CASE WHEN TG_TABLE_NAME='scan' THEN interval '0' ELSE interval '15 seconds' END);
 END IF;
 RETURN NULL;
END $$;

CREATE FUNCTION mymedia.record_change_time() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF (NEW.fingerprint,NEW.series,NEW.episode,NEW.removed)
         IS DISTINCT FROM (OLD.fingerprint,OLD.series,OLD.episode,OLD.removed)
    THEN NEW.changed_at:=now(); END IF;
    RETURN NEW;
END $$;

CREATE FUNCTION mymedia.refresh_reset() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF NEW.fingerprint<>OLD.fingerprint OR
       (NEW.refresh_at IS NOT NULL AND NEW.refresh_at IS DISTINCT FROM OLD.refresh_at AND NEW.refreshed_at IS NOT DISTINCT FROM OLD.refreshed_at) THEN
        NEW.refresh_hold:=NULL;
        NEW.refresh_failures:=0;
    END IF;
    RETURN NEW;
END $$;

CREATE FUNCTION mymedia.reset_verified_fields() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    DELETE FROM mymedia.anime_identification_property WHERE item_id=NEW.item_id;
    RETURN NULL;
END $$;

CREATE FUNCTION mymedia.search_terms(item uuid) RETURNS text
    LANGUAGE sql STABLE PARALLEL SAFE
    AS $$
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

CREATE FUNCTION mymedia.subtitle_failure_notice() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE lib text; film text; numbered boolean; msg text;
BEGIN
 SELECT l.name,regexp_replace(c.path,'^.*/',''),c.provider='av'
 INTO lib,film,numbered FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE c.id=NEW.item_id;
 IF lib IS NULL THEN RETURN NULL; END IF;
 msg:=CASE WHEN numbered THEN '番号影片' ELSE left(regexp_replace(film,'[[:cntrl:]]',' ','g'),120) END
   ||E'\n'||coalesce(nullif(NEW.stage,''),'字幕处理')
   ||' · '||CASE WHEN numbered THEN '请在后台查看失败原因'
      ELSE coalesce(nullif(left(NEW.detail,240),''),'未返回错误信息') END;
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES('字幕处理失败',lib,msg,now()+interval '15 seconds');
 RETURN NULL;
END $$;

CREATE FUNCTION mymedia.subtitle_identity(item uuid) RETURNS text
    LANGUAGE sql STABLE
    AS $$
    SELECT encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,c.provider,c.external_id,c.year,c.season,c.episode,
        c.meta_title,c.meta_original,c.meta_date,
        ('title'=ANY(c.locked) OR c.meta_verified_title IS NOT TRUE)::text,
        ('original'=ANY(c.locked) OR c.meta_verified_original IS NOT TRUE)::text
    ]::text,'UTF8')),'hex')
    FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
    WHERE c.id=item
$$;

CREATE FUNCTION mymedia.sync_catalog_card() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        DELETE FROM mymedia.catalog_card WHERE id=OLD.id;
    END IF;
    IF TG_OP <> 'DELETE' AND NOT NEW.removed THEN
        INSERT INTO mymedia.catalog_card SELECT * FROM mymedia.catalog_card_source WHERE id=NEW.id;
    END IF;
    RETURN NULL;
END $$;

CREATE FUNCTION mymedia.trim_events() RETURNS void
    LANGUAGE plpgsql
    AS $$
DECLARE cap bigint; age_days integer;
BEGIN
 UPDATE mymedia.event_policy SET trimmed=now()
 WHERE trimmed IS NULL OR trimmed<now()-interval '5 minutes'
 RETURNING mib*1048576,days INTO cap,age_days;
 IF NOT FOUND THEN RETURN; END IF;
 DELETE FROM mymedia.event_log WHERE created<now()-make_interval(days=>age_days);
 DELETE FROM mymedia.event_log WHERE id <= (
    SELECT id FROM (
     SELECT id,sum(pg_column_size(e)) OVER (ORDER BY id DESC) volume FROM mymedia.event_log e
    ) t WHERE volume>cap ORDER BY id DESC LIMIT 1
 );
END $$;

CREATE FUNCTION mymedia.wake_worker() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    PERFORM pg_notify('mymedia_workers', TG_TABLE_NAME);
    RETURN NULL;
END
$$;

CREATE FUNCTION mymedia.work_claim(category text, playing boolean) RETURNS boolean
    LANGUAGE plpgsql
    AS $$
DECLARE capacity integer; active integer; checks integer; analyses integer;
BEGIN
    IF NOT pg_try_advisory_xact_lock(CASE WHEN category='metadata' THEN 484917307 WHEN category='subtitle' THEN 484917306 ELSE 484917305 END)
       THEN RETURN false; END IF;
    SELECT CASE WHEN playing AND idle THEN 0 WHEN playing THEN least(1,slots) ELSE slots END
    INTO capacity FROM mymedia.work_limit WHERE kind=category;
    IF capacity IS NULL OR capacity=0 OR NOT mymedia.work_ready(category) THEN RETURN false; END IF;
    IF category='metadata' THEN
        SELECT count(*) INTO active FROM mymedia.catalog WHERE claim IS NOT NULL AND claimed_until>=now();
        active := active + (SELECT count(*) FROM mymedia.harvest WHERE claim IS NOT NULL AND due>=now());
        RETURN active<capacity;
    END IF;
    IF category='subtitle' THEN
        SELECT count(*) INTO active FROM mymedia.subtitle_job WHERE status='running' AND updated>=now()-interval '1 minute';
        RETURN active<capacity;
    END IF;
    SELECT count(*) INTO checks FROM mymedia.deep_check WHERE status='running' AND updated>=now()-interval '1 minute';
    SELECT count(*) INTO analyses FROM mymedia.segment_analysis WHERE status='running' AND updated>=now()-interval '1 minute';
    RETURN (CASE WHEN category='deep' THEN checks ELSE analyses END)<capacity
       AND checks+analyses<(SELECT CASE WHEN playing THEN 1 ELSE max(slots) END
                           FROM mymedia.work_limit WHERE kind IN ('deep','segment'));
END $$;

CREATE FUNCTION mymedia.work_ready(category text) RETURNS boolean
    LANGUAGE sql STABLE
    AS $$
 SELECT slots>0 AND (category<>'file' OR slots>(SELECT count(*) FROM mymedia.file_plan WHERE status='running'))
 AND (cooldown=0 OR coalesce(
   CASE category
    WHEN 'metadata' THEN greatest((SELECT max(refreshed_at) FROM mymedia.catalog),(SELECT max(finished) FROM mymedia.harvest))
    WHEN 'subtitle' THEN (SELECT max(updated) FROM mymedia.subtitle_job WHERE status IN ('failed','done'))
    WHEN 'segment' THEN (SELECT max(updated) FROM mymedia.segment_analysis WHERE status IN ('failed','done'))
    WHEN 'deep' THEN (SELECT max(updated) FROM mymedia.deep_check WHERE status IN ('failed','done'))
    WHEN 'file' THEN (SELECT max(updated) FROM mymedia.file_plan WHERE status NOT IN ('running','preview'))
   END <= now()-make_interval(secs=>cooldown),true))
 FROM mymedia.work_limit WHERE kind=category
$$;

CREATE FUNCTION mymedia.work_transition() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE policy mymedia.work_limit%ROWTYPE;
BEGIN
    IF NEW.status IS DISTINCT FROM OLD.status OR NEW.lease IS DISTINCT FROM OLD.lease
       OR NEW.priority IS DISTINCT FROM OLD.priority THEN
        NEW.control := gen_random_uuid();
    END IF;
    IF NEW.status = 'running' AND NEW.lease IS DISTINCT FROM OLD.lease THEN
        NEW.started := now();
        NEW.progress := 0;
        NEW.retry_at := NULL;
    ELSIF NEW.status = 'failed' AND OLD.status = 'running' THEN
        SELECT * INTO policy FROM mymedia.work_limit WHERE kind=TG_ARGV[0];
        IF NEW.failures < policy.retries THEN
            NEW.failures := NEW.failures + 1;
            NEW.status := 'queued';
            NEW.retry_at := now()+make_interval(secs=>policy.delay);
        END IF;
    ELSIF NEW.status = 'queued' AND OLD.status NOT IN ('paused','running','queued') THEN
        NEW.failures := 0;
        NEW.retry_at := NULL;
        NEW.control := gen_random_uuid();
    END IF;
    RETURN NEW;
END $$;

-- Foreign keys

ALTER TABLE mymedia.anime_broadcast_property
    ADD CONSTRAINT anime_broadcast_property_subject_position_fkey FOREIGN KEY (subject, "position") REFERENCES mymedia.anime_broadcast(subject, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.anime_broadcast
    ADD CONSTRAINT anime_broadcast_subject_fkey FOREIGN KEY (subject) REFERENCES mymedia.anime_catalog(subject) ON DELETE CASCADE;
ALTER TABLE mymedia.anime_episode
    ADD CONSTRAINT anime_episode_bangumi_fkey FOREIGN KEY (bangumi) REFERENCES mymedia.anime_subject(bangumi);
ALTER TABLE mymedia.anime_identification
    ADD CONSTRAINT anime_identification_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.anime_identification_property
    ADD CONSTRAINT anime_identification_property_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.anime_identification(item_id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.anime_relation_property
    ADD CONSTRAINT anime_relation_property_subject_position_fkey FOREIGN KEY (subject, "position") REFERENCES mymedia.anime_relation(subject, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.anime_relation
    ADD CONSTRAINT anime_relation_subject_fkey FOREIGN KEY (subject) REFERENCES mymedia.bangumi_relations(subject) ON DELETE CASCADE;
ALTER TABLE mymedia.appearance_property
    ADD CONSTRAINT appearance_property_singleton_fkey FOREIGN KEY (singleton) REFERENCES mymedia.appearance(singleton) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.bookmark
    ADD CONSTRAINT bookmark_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id);
ALTER TABLE mymedia.catalog_content
    ADD CONSTRAINT catalog_content_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.catalog_credit
    ADD CONSTRAINT catalog_credit_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE mymedia.catalog_identifier
    ADD CONSTRAINT catalog_identifier_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE mymedia.catalog_item
    ADD CONSTRAINT catalog_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id);
ALTER TABLE mymedia.catalog_log
    ADD CONSTRAINT catalog_log_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id);
ALTER TABLE mymedia.catalog_property
    ADD CONSTRAINT catalog_property_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.catalog_rating
    ADD CONSTRAINT catalog_rating_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE mymedia.catalog_track
    ADD CONSTRAINT catalog_track_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE mymedia.catalog_translation
    ADD CONSTRAINT catalog_translation_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE mymedia.choice_property
    ADD CONSTRAINT choice_property_job_id_position_fkey FOREIGN KEY (job_id, "position") REFERENCES mymedia.harvest_choice(job_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.collection_edit
    ADD CONSTRAINT collection_edit_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.collection_settings(library_id) ON DELETE CASCADE;
ALTER TABLE mymedia.collection_member
    ADD CONSTRAINT collection_member_library_id_group_id_fkey FOREIGN KEY (library_id, group_id) REFERENCES mymedia.collection_edit(library_id, group_id) ON DELETE CASCADE;
ALTER TABLE mymedia.collection_part
    ADD CONSTRAINT collection_part_external_id_language_fkey FOREIGN KEY (external_id, language) REFERENCES mymedia.collection_source(external_id, language) ON DELETE CASCADE;
ALTER TABLE mymedia.collection_part_property
    ADD CONSTRAINT collection_part_property_external_id_language_position_fkey FOREIGN KEY (external_id, language, "position") REFERENCES mymedia.collection_part(external_id, language, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.collection_settings
    ADD CONSTRAINT collection_settings_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.content_property
    ADD CONSTRAINT content_property_item_id_position_fkey FOREIGN KEY (item_id, "position") REFERENCES mymedia.catalog_content(item_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.credit_property
    ADD CONSTRAINT credit_property_item_id_position_fkey FOREIGN KEY (item_id, "position") REFERENCES mymedia.catalog_credit(item_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.deep_check
    ADD CONSTRAINT deep_check_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.deep_finding
    ADD CONSTRAINT deep_finding_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.deep_check(item_id) ON DELETE CASCADE;
ALTER TABLE mymedia.deep_schedule
    ADD CONSTRAINT deep_schedule_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.detected_segment
    ADD CONSTRAINT detected_segment_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.duplicate_ignore
    ADD CONSTRAINT duplicate_ignore_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.edition
    ADD CONSTRAINT edition_media_id_fkey FOREIGN KEY (media_id) REFERENCES mymedia.media(id);
ALTER TABLE mymedia.episode_override
    ADD CONSTRAINT episode_override_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.episode_target
    ADD CONSTRAINT episode_target_bangumi_episode_fkey FOREIGN KEY (bangumi_episode) REFERENCES mymedia.anime_episode(bangumi_episode) ON DELETE CASCADE;
ALTER TABLE mymedia.episode_target_property
    ADD CONSTRAINT episode_target_property_bangumi_episode_position_fkey FOREIGN KEY (bangumi_episode, "position") REFERENCES mymedia.episode_target(bangumi_episode, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.file_digest
    ADD CONSTRAINT file_digest_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.file_plan
    ADD CONSTRAINT file_plan_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id);
ALTER TABLE mymedia.file_plan
    ADD CONSTRAINT file_plan_undo_of_fkey FOREIGN KEY (undo_of) REFERENCES mymedia.file_plan(id);
ALTER TABLE mymedia.guide_episode_property
    ADD CONSTRAINT guide_episode_property_provider_external_id_language_mappi_fkey FOREIGN KEY (provider, external_id, language, mapping, "position") REFERENCES mymedia.guide_episode(provider, external_id, language, mapping, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.guide_episode
    ADD CONSTRAINT guide_episode_provider_external_id_language_mapping_fkey FOREIGN KEY (provider, external_id, language, mapping) REFERENCES mymedia.guide(provider, external_id, language, mapping) ON DELETE CASCADE;
ALTER TABLE mymedia.harvest_chapter
    ADD CONSTRAINT harvest_chapter_job_id_source_position_fkey FOREIGN KEY (job_id, source_position) REFERENCES mymedia.harvest_snapshot(job_id, "position") ON DELETE CASCADE;
ALTER TABLE mymedia.harvest_choice
    ADD CONSTRAINT harvest_choice_job_id_fkey FOREIGN KEY (job_id) REFERENCES mymedia.harvest(id) ON DELETE CASCADE;
ALTER TABLE mymedia.harvest
    ADD CONSTRAINT harvest_library_fkey FOREIGN KEY (library) REFERENCES mymedia.library(id);
ALTER TABLE mymedia.harvest_record
    ADD CONSTRAINT harvest_record_job_id_fkey FOREIGN KEY (job_id) REFERENCES mymedia.harvest(id) ON DELETE CASCADE;
ALTER TABLE mymedia.harvest_selection
    ADD CONSTRAINT harvest_selection_job_id_fkey FOREIGN KEY (job_id) REFERENCES mymedia.harvest(id) ON DELETE CASCADE;
ALTER TABLE mymedia.harvest_snapshot
    ADD CONSTRAINT harvest_snapshot_job_id_fkey FOREIGN KEY (job_id) REFERENCES mymedia.harvest_record(job_id) ON DELETE CASCADE;
ALTER TABLE mymedia.hidden_work
    ADD CONSTRAINT hidden_work_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id);
ALTER TABLE mymedia.intent_property
    ADD CONSTRAINT intent_property_id_fkey FOREIGN KEY (id) REFERENCES mymedia.file_plan(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.library_property
    ADD CONSTRAINT library_property_id_fkey FOREIGN KEY (id) REFERENCES mymedia.library(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.manifest_property
    ADD CONSTRAINT manifest_property_id_fkey FOREIGN KEY (id) REFERENCES mymedia.file_plan(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.media_file
    ADD CONSTRAINT media_file_edition_id_fkey FOREIGN KEY (edition_id) REFERENCES mymedia.edition(id);
ALTER TABLE mymedia.media
    ADD CONSTRAINT media_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id);
ALTER TABLE mymedia.media_sample
    ADD CONSTRAINT media_sample_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.media_sample
    ADD CONSTRAINT media_sample_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.metadata_response_property
    ADD CONSTRAINT metadata_response_property_digest_fkey FOREIGN KEY (digest) REFERENCES mymedia.metadata_response(digest) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.organize_attempt
    ADD CONSTRAINT organize_attempt_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.organize_rule
    ADD CONSTRAINT organize_rule_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.plan_path
    ADD CONSTRAINT plan_path_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES mymedia.file_plan(id) ON DELETE CASCADE;
ALTER TABLE mymedia.plan_path_property
    ADD CONSTRAINT plan_path_property_plan_id_position_fkey FOREIGN KEY (plan_id, "position") REFERENCES mymedia.plan_path(plan_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.plan_receipt
    ADD CONSTRAINT plan_receipt_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES mymedia.file_plan(id) ON DELETE CASCADE;
ALTER TABLE mymedia.plan_receipt_property
    ADD CONSTRAINT plan_receipt_property_plan_id_position_fkey FOREIGN KEY (plan_id, "position") REFERENCES mymedia.plan_receipt(plan_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.plan_selection
    ADD CONSTRAINT plan_selection_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES mymedia.file_plan(id) ON DELETE CASCADE;
ALTER TABLE mymedia.plan_subscription_item
    ADD CONSTRAINT plan_subscription_item_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES mymedia.file_plan(id) ON DELETE CASCADE;
ALTER TABLE mymedia.play_session
    ADD CONSTRAINT play_session_file_id_fkey FOREIGN KEY (file_id) REFERENCES mymedia.media_file(id);
ALTER TABLE mymedia.play_session
    ADD CONSTRAINT play_session_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id);
ALTER TABLE mymedia.preferred_version
    ADD CONSTRAINT preferred_version_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.probe_property
    ADD CONSTRAINT probe_property_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.record_property
    ADD CONSTRAINT record_property_job_id_fkey FOREIGN KEY (job_id) REFERENCES mymedia.harvest_record(job_id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.rejection_property
    ADD CONSTRAINT rejection_property_item_id_position_fkey FOREIGN KEY (item_id, "position") REFERENCES mymedia.reserved_rejection(item_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.request_property
    ADD CONSTRAINT request_property_id_fkey FOREIGN KEY (id) REFERENCES mymedia.harvest(id) ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.reserved_rejection
    ADD CONSTRAINT reserved_rejection_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.subtitle_job(item_id) ON DELETE CASCADE;
ALTER TABLE mymedia.resume
    ADD CONSTRAINT resume_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id);
ALTER TABLE mymedia.resume
    ADD CONSTRAINT resume_session_fkey FOREIGN KEY (session) REFERENCES mymedia.play_session(id);
ALTER TABLE mymedia.sample_match
    ADD CONSTRAINT sample_match_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.media_sample(item_id) ON DELETE CASCADE;
ALTER TABLE mymedia.sample_slice
    ADD CONSTRAINT sample_slice_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.media_sample(item_id) ON DELETE CASCADE;
ALTER TABLE mymedia.sample_slice_property
    ADD CONSTRAINT sample_slice_property_item_id_position_fkey FOREIGN KEY (item_id, "position") REFERENCES mymedia.sample_slice(item_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.scan
    ADD CONSTRAINT scan_depends_on_fkey FOREIGN KEY (depends_on) REFERENCES mymedia.scan(id);
ALTER TABLE mymedia.scan
    ADD CONSTRAINT scan_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id);
ALTER TABLE mymedia.segment_analysis
    ADD CONSTRAINT segment_analysis_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.segment_analysis
    ADD CONSTRAINT segment_analysis_peer_id_fkey FOREIGN KEY (peer_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.segment_candidate
    ADD CONSTRAINT segment_candidate_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.segment_analysis(item_id) ON DELETE CASCADE;
ALTER TABLE mymedia.short_file
    ADD CONSTRAINT short_file_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.skip_mark
    ADD CONSTRAINT skip_mark_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.skip_policy
    ADD CONSTRAINT skip_policy_library_id_fkey FOREIGN KEY (library_id) REFERENCES mymedia.library(id) ON DELETE CASCADE;
ALTER TABLE mymedia.subject_target
    ADD CONSTRAINT subject_target_bangumi_fkey FOREIGN KEY (bangumi) REFERENCES mymedia.anime_subject(bangumi) ON DELETE CASCADE;
ALTER TABLE mymedia.subject_target_property
    ADD CONSTRAINT subject_target_property_bangumi_position_fkey FOREIGN KEY (bangumi, "position") REFERENCES mymedia.subject_target(bangumi, "position") ON UPDATE CASCADE ON DELETE CASCADE;
ALTER TABLE mymedia.subtitle_job
    ADD CONSTRAINT subtitle_job_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.subtitle_rejected_source
    ADD CONSTRAINT subtitle_rejected_source_item_id_fkey FOREIGN KEY (item_id) REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE;
ALTER TABLE mymedia.track_property
    ADD CONSTRAINT track_property_item_id_position_fkey FOREIGN KEY (item_id, "position") REFERENCES mymedia.catalog_track(item_id, "position") ON UPDATE CASCADE ON DELETE CASCADE;

-- Indexes

CREATE UNIQUE INDEX active_scan ON mymedia.scan USING btree (library_id) WHERE (status = ANY (ARRAY['queued'::text, 'running'::text, 'paused'::text]));
CREATE INDEX anime_episode_subject ON mymedia.anime_episode USING btree (bangumi);
CREATE INDEX anime_premiere ON mymedia.anime_catalog USING btree (premiere);
CREATE INDEX anime_sequel_links ON mymedia.anime_catalog USING gin (sequels);
CREATE INDEX bookmark_item ON mymedia.bookmark USING btree (item_id, start_seconds, id) WHERE (NOT removed);
CREATE INDEX bookmark_recent ON mymedia.bookmark USING btree (created DESC, id DESC) WHERE (NOT removed);
CREATE INDEX card_library ON mymedia.catalog_card USING btree (library_id);
CREATE INDEX card_subject ON mymedia.catalog_card USING btree (subject) WHERE (subject IS NOT NULL);
CREATE INDEX catalog_air_day ON mymedia.catalog_item USING btree (episode_air_date) WHERE ((NOT removed) AND (NOT held) AND (missing_since IS NULL) AND (episode <> ''::text) AND (problem = ''::text));
CREATE INDEX catalog_bangumi ON mymedia.catalog_item USING btree (external_id) WHERE ((provider = 'bangumi'::text) AND (NOT removed));
CREATE INDEX catalog_cut ON mymedia.catalog_item USING btree (mymedia.cut_key(library_id, path, manual_cut));
CREATE INDEX catalog_due ON mymedia.catalog_item USING btree (refresh_at) WHERE (refresh_at IS NOT NULL);
CREATE INDEX catalog_external ON mymedia.catalog_identifier USING btree (provider, external_id) WHERE (length(external_id) <= 256);
CREATE INDEX catalog_home_work ON mymedia.catalog_item USING btree (library_id, series, year, (
CASE
    WHEN (series = ''::text) THEN id
    ELSE NULL::uuid
END), added_at DESC, id) INCLUDE (season, episode) WHERE (NOT removed);
CREATE INDEX catalog_log_item ON mymedia.catalog_log USING btree (item_id, created_at DESC);
CREATE INDEX catalog_names ON mymedia.catalog_item USING gin (mymedia.catalog_names(series, meta_title, meta_original, meta_release_name, meta_aliases, meta_source_aliases)) WHERE ((NOT removed) AND (external_id <> ''::text));
CREATE INDEX catalog_page ON mymedia.catalog_item USING btree (library_id, id) WHERE (NOT removed);
CREATE INDEX catalog_recent ON mymedia.catalog_item USING btree (added_at DESC, id) WHERE (NOT removed);
CREATE INDEX catalog_root ON mymedia.catalog_item USING btree (library_id, root);
CREATE INDEX catalog_series ON mymedia.catalog_item USING btree (library_id, series, season);
CREATE INDEX catalog_subject ON mymedia.catalog_item USING btree (mymedia.catalog_subject(provider, external_id, meta_bangumi_id)) WHERE ((NOT removed) AND (mymedia.catalog_subject(provider, external_id, meta_bangumi_id) IS NOT NULL));
CREATE INDEX catalog_subscription_identity ON mymedia.catalog_item USING btree (split_part(fingerprint, ':'::text, 1), split_part(fingerprint, ':'::text, 2)) WHERE (NOT removed);
CREATE INDEX catalog_translated_work ON mymedia.catalog_item USING btree (library_id, provider, external_id) WHERE (NOT removed);
CREATE INDEX catalog_updates ON mymedia.catalog_item USING btree (changed_at DESC, id) WHERE (NOT removed);
CREATE INDEX catalog_watch_key ON mymedia.catalog_item USING btree (mymedia.watch_key(library_id, path));
CREATE INDEX catalog_work_added ON mymedia.catalog_item USING btree (library_id, COALESCE(NULLIF(series, ''::text), (id)::text), year, added_at DESC, id) INCLUDE (series) WHERE (NOT removed);
CREATE INDEX catalog_work_identity ON mymedia.catalog_item USING btree (library_id, COALESCE((((library_id)::text || '/tmdb-'::text) || "substring"(path, '(?i)\[tmdbid=([0-9]+)\]'::text)), mymedia.work_key(library_id, series, year, id))) WHERE (NOT removed);
CREATE INDEX credit_person ON mymedia.catalog_credit USING btree (person_id) WHERE (person_id ~ '^[1-9][0-9]{0,9}$'::text);
CREATE INDEX deep_pending ON mymedia.deep_check USING btree (due) WHERE (status = 'queued'::text);
CREATE INDEX deep_recent ON mymedia.deep_check USING btree (updated DESC);
CREATE INDEX episode_reverse ON mymedia.episode_target USING btree (tmdb_id, season, episode) WHERE (("position" = 1) AND (kind = 'tv'::text));
CREATE INDEX event_category ON mymedia.event_log USING btree (category, id DESC);
CREATE INDEX event_date ON mymedia.event_log USING btree (created);
CREATE INDEX file_path ON mymedia.media_file USING btree (path);
CREATE UNIQUE INDEX file_plan_busy ON mymedia.file_plan USING btree (library_id) WHERE (status = 'running'::text);
CREATE INDEX file_plan_history ON mymedia.file_plan USING btree (library_id, updated DESC);
CREATE INDEX file_recent ON mymedia.file_plan USING btree (updated DESC) WHERE (status <> 'preview'::text);
CREATE INDEX guide_number ON mymedia.guide_episode USING btree (provider, external_id, language, mapping, season, episode) INCLUDE (air);
CREATE INDEX harvest_batch ON mymedia.harvest USING btree (batch);
CREATE INDEX harvest_due ON mymedia.harvest USING btree (due) WHERE (status = ANY (ARRAY['queued'::text, 'running'::text]));
CREATE INDEX harvest_export ON mymedia.harvest USING btree (due) WHERE (output = 'pending'::text);
CREATE INDEX harvest_finish ON mymedia.harvest USING btree (finished DESC) WHERE (finished IS NOT NULL);
CREATE INDEX harvest_library ON mymedia.harvest USING btree (library, created DESC, id);
CREATE INDEX harvest_match ON mymedia.harvest USING btree (library, search_query, media_kind, created DESC) WHERE ((status = 'done'::text) AND confirmed);
CREATE INDEX member_part ON mymedia.collection_member USING btree (library_id, group_id, operation, part);
CREATE INDEX metadata_claimed ON mymedia.catalog_item USING btree (claimed_until) WHERE (claim IS NOT NULL);
CREATE INDEX metadata_recent ON mymedia.catalog_item USING btree (refreshed_at DESC) WHERE (refreshed_at IS NOT NULL);
CREATE INDEX metadata_response_expiry ON mymedia.metadata_response USING btree (expires);
CREATE INDEX notice_due ON mymedia.notice USING btree (due) WHERE (due IS NOT NULL);
CREATE INDEX outbox_pending ON mymedia.outbox USING btree (queued_at, event_id) WHERE (published IS NULL);
CREATE INDEX sample_duration ON mymedia.media_sample USING btree (library_id, duration);
CREATE INDEX scan_by_library ON mymedia.scan USING btree (library_id, created_at DESC);
CREATE INDEX scan_ready ON mymedia.scan USING btree (priority DESC, created_at) WHERE (status = ANY (ARRAY['queued'::text, 'running'::text]));
CREATE INDEX scan_recent ON mymedia.scan USING btree (updated DESC, id);
CREATE INDEX segment_queue ON mymedia.segment_analysis USING btree (updated) WHERE (status = ANY (ARRAY['queued'::text, 'running'::text]));
CREATE INDEX segment_recent ON mymedia.segment_analysis USING btree (updated DESC);
CREATE INDEX subtitle_queue ON mymedia.subtitle_job USING btree (updated) WHERE (status = ANY (ARRAY['queued'::text, 'running'::text]));
CREATE INDEX subtitle_recent ON mymedia.subtitle_job USING btree (updated DESC);
CREATE INDEX translation_title ON mymedia.catalog_translation USING btree (md5(mymedia.name_key(source_text))) WHERE (field = 'title'::text);
CREATE INDEX viewing_by_cut ON mymedia.play_session USING btree (watch_key, started_at DESC);
CREATE INDEX viewing_by_time ON mymedia.play_session USING btree (started_at DESC, id DESC) WHERE ((sequence > 0) AND (NOT hidden));

-- Triggers

CREATE TRIGGER clear_candidates BEFORE UPDATE OF status ON mymedia.segment_analysis FOR EACH ROW WHEN (((new.status = 'queued'::text) OR ((old.status = 'running'::text) AND (new.status = ANY (ARRAY['done'::text, 'failed'::text]))))) EXECUTE FUNCTION mymedia.clear_segment_candidates();
CREATE TRIGGER clear_findings AFTER UPDATE OF status ON mymedia.deep_check FOR EACH ROW WHEN ((new.status = ANY (ARRAY['queued'::text, 'done'::text, 'failed'::text]))) EXECUTE FUNCTION mymedia.clear_findings();
CREATE TRIGGER clear_receipt AFTER UPDATE OF generated_subtitle_digest ON mymedia.catalog_item FOR EACH ROW WHEN ((old.generated_subtitle_digest IS DISTINCT FROM new.generated_subtitle_digest)) EXECUTE FUNCTION mymedia.clear_receipt();
CREATE TRIGGER deep_notice AFTER UPDATE OF status ON mymedia.deep_check FOR EACH ROW WHEN (((old.status <> new.status) AND ((new.status = 'failed'::text) OR ((new.status = 'done'::text) AND (new.finding_count > 0))))) EXECUTE FUNCTION mymedia.queue_notice();
CREATE TRIGGER invalidate_reads AFTER INSERT OR DELETE OR UPDATE ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_reads AFTER INSERT OR DELETE OR UPDATE ON mymedia.favorite FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_reads AFTER INSERT OR DELETE OR UPDATE ON mymedia.guide FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_reads AFTER INSERT OR DELETE OR UPDATE ON mymedia.library FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_reads AFTER INSERT OR DELETE OR UPDATE ON mymedia.play_session FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_reads AFTER INSERT OR DELETE OR UPDATE ON mymedia.playlist FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_reads AFTER INSERT OR DELETE OR UPDATE ON mymedia.resume FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.catalog_item FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.favorite FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.guide FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.library FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.play_session FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.playlist FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.resume FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads();
CREATE TRIGGER keep_hidden BEFORE INSERT OR UPDATE OF removed, series, year ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.keep_hidden();
CREATE TRIGGER log_deep AFTER INSERT OR UPDATE OF status ON mymedia.deep_check FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('deep');
CREATE TRIGGER log_files AFTER UPDATE OF status ON mymedia.file_plan FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE TRIGGER log_metadata AFTER INSERT ON mymedia.catalog_log FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE TRIGGER log_play AFTER INSERT ON mymedia.play_session FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE TRIGGER log_scan AFTER INSERT OR UPDATE OF status ON mymedia.scan FOR EACH ROW EXECUTE FUNCTION mymedia.capture_event();
CREATE TRIGGER log_segment AFTER INSERT OR UPDATE OF status ON mymedia.segment_analysis FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('segment');
CREATE TRIGGER log_subtitle AFTER INSERT OR UPDATE OF status, stage, detail ON mymedia.subtitle_job FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('subtitle');
CREATE TRIGGER metadata_duration AFTER UPDATE OF claim ON mymedia.catalog_item FOR EACH ROW WHEN (((old.claim IS NOT NULL) AND (new.claim IS NULL) AND (new.refreshed_at IS DISTINCT FROM old.refreshed_at))) EXECUTE FUNCTION mymedia.observe_duration('metadata');
CREATE TRIGGER metadata_notice AFTER UPDATE OF refreshed_at ON mymedia.catalog_item FOR EACH ROW WHEN (((new.refreshed_at IS DISTINCT FROM old.refreshed_at) AND (((new.refresh_failures > 0) AND ((old.refresh_failures = 0) OR (old.note ~~ '采集失败，%'::text))) OR (((new.note = '未找到唯一匹配'::text) OR (new.note ~~ '已采集%映射%'::text)) AND (old.note IS DISTINCT FROM new.note))))) EXECUTE FUNCTION mymedia.queue_notice();
CREATE TRIGGER record_change AFTER INSERT OR UPDATE ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.catalog_changed();
CREATE TRIGGER refresh_reset BEFORE UPDATE OF fingerprint, refresh_at ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.refresh_reset();
CREATE TRIGGER reset_verified_fields AFTER UPDATE OF verified_kind, verified_tmdb_id, verified_season, verified_episode ON mymedia.anime_identification FOR EACH ROW EXECUTE FUNCTION mymedia.reset_verified_fields();
CREATE TRIGGER root_state AFTER UPDATE OF unavailable ON mymedia.library FOR EACH ROW WHEN ((new.unavailable IS DISTINCT FROM old.unavailable)) EXECUTE FUNCTION mymedia.log_root_state();
CREATE TRIGGER scan_notice AFTER UPDATE OF status ON mymedia.scan FOR EACH ROW WHEN (((old.status <> new.status) AND (new.status = ANY (ARRAY['completed'::text, 'failed'::text])))) EXECUTE FUNCTION mymedia.queue_notice();
CREATE TRIGGER shelf_updated BEFORE UPDATE ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.record_change_time();
CREATE TRIGGER subtitle_duration AFTER UPDATE OF status ON mymedia.subtitle_job FOR EACH ROW WHEN (((old.status = 'running'::text) AND (new.status = 'done'::text))) EXECUTE FUNCTION mymedia.observe_duration('subtitle');
CREATE TRIGGER subtitle_notice AFTER UPDATE OF status ON mymedia.subtitle_job FOR EACH ROW WHEN (((old.status <> new.status) AND (new.status = 'failed'::text))) EXECUTE FUNCTION mymedia.subtitle_failure_notice();
CREATE TRIGGER sync_catalog_card AFTER INSERT OR DELETE OR UPDATE OF library_id, series, year, season, episode, provider, external_id, meta_title, meta_bangumi_id, meta_group_id, path, thumbnail, root, missing_since, held, problem, claim, refresh_at, removed ON mymedia.catalog_item FOR EACH ROW EXECUTE FUNCTION mymedia.sync_catalog_card();
CREATE TRIGGER wake_delivery AFTER INSERT OR UPDATE OF due ON mymedia.notice FOR EACH ROW WHEN ((new.due IS NOT NULL)) EXECUTE FUNCTION mymedia.wake_worker();
CREATE TRIGGER wake_index AFTER INSERT ON mymedia.outbox FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();
CREATE TRIGGER wake_watcher AFTER INSERT OR DELETE OR UPDATE OF roots, watch, retired ON mymedia.library FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();
CREATE TRIGGER work_transition BEFORE UPDATE ON mymedia.deep_check FOR EACH ROW EXECUTE FUNCTION mymedia.work_transition('deep');
CREATE TRIGGER work_transition BEFORE UPDATE ON mymedia.segment_analysis FOR EACH ROW EXECUTE FUNCTION mymedia.work_transition('segment');
CREATE TRIGGER work_transition BEFORE UPDATE ON mymedia.subtitle_job FOR EACH ROW EXECUTE FUNCTION mymedia.work_transition('subtitle');

-- The setup transaction supplies the server settings and upgrade log.
INSERT INTO mymedia.schema_version(version) VALUES(38);
INSERT INTO mymedia.publish_state DEFAULT VALUES;
INSERT INTO mymedia.event_policy DEFAULT VALUES;
INSERT INTO mymedia.appearance DEFAULT VALUES;
INSERT INTO mymedia.maintenance DEFAULT VALUES;
INSERT INTO mymedia.work_limit(kind) VALUES ('subtitle'),('segment'),('deep'),('file');
INSERT INTO mymedia.work_limit(kind,idle,retries,delay) VALUES ('metadata',false,3,900);
