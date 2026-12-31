-- Keep the input order (including repeated external sequel IDs).
DROP VIEW mymedia.anime_quarters;
CREATE TABLE mymedia.anime_sequel (
    subject integer NOT NULL REFERENCES mymedia.anime_catalog(subject) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position > 0),
    sequel integer NOT NULL,
    PRIMARY KEY (subject,position)
);
INSERT INTO mymedia.anime_sequel
SELECT subject,i-array_lower(sequels,1)+1,sequels[i]
FROM mymedia.anime_catalog CROSS JOIN LATERAL generate_subscripts(sequels,1) AS i;
CREATE INDEX anime_sequel_target ON mymedia.anime_sequel(sequel,subject);
ALTER TABLE mymedia.anime_catalog DROP COLUMN sequels;
CREATE VIEW mymedia.anime_quarters AS
SELECT a.*,date_trunc('quarter',a.premiere::timestamp)::date AS quarter_start,
 (SELECT count(*)::int FROM mymedia.anime_broadcast b WHERE b.subject=a.subject) listed
FROM mymedia.anime_catalog a WHERE a.premiere IS NOT NULL;

CREATE TABLE mymedia.playlist_item (
    playlist_id uuid NOT NULL REFERENCES mymedia.playlist(id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position > 0),
    item_id uuid NOT NULL REFERENCES mymedia.catalog_item(id),
    PRIMARY KEY (playlist_id,position),
    UNIQUE (playlist_id,item_id)
);
INSERT INTO mymedia.playlist_item
SELECT id,i-array_lower(items,1)+1,items[i]
FROM mymedia.playlist CROSS JOIN LATERAL generate_subscripts(items,1) AS i;
CREATE INDEX playlist_item_lookup ON mymedia.playlist_item(item_id);
ALTER TABLE mymedia.playlist DROP COLUMN items;

-- One database owns one scheduler. The revision advances in the transaction
-- that writes the changed subscriptions, transfers and delivery receipts.
CREATE TABLE mymedia.acquisition_state (
    singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
    revision bigint NOT NULL CHECK(revision > 0),
    imported_at timestamptz NOT NULL DEFAULT now(),
    changed_at timestamptz NOT NULL DEFAULT now()
);

-- A shared identity for parent/child ownership. A named slot, a map key and
-- an ordered position have different meanings. Scalar members use native
-- columns. Business records have a one-to-one detail row below.
CREATE TABLE mymedia.acquisition_record (
    id uuid PRIMARY KEY,
    singleton boolean NOT NULL DEFAULT true REFERENCES mymedia.acquisition_state ON DELETE CASCADE,
    parent_id uuid REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    relation text NOT NULL,
    entry_key text,
    position integer CHECK(position > 0),
    model text NOT NULL,
    shape text NOT NULL CHECK(shape IN ('object','array','null','number','boolean','string')),
    string_value text,
    number_value numeric,
    boolean_value boolean,
    CHECK ((shape='number')=(number_value IS NOT NULL)
       AND (shape='string')=(string_value IS NOT NULL)
       AND (shape='boolean')=(boolean_value IS NOT NULL)),
    CHECK (entry_key IS NULL OR position IS NULL),
    CHECK ((parent_id IS NULL)=(relation='root'))
);
CREATE UNIQUE INDEX acquisition_root ON mymedia.acquisition_record(singleton) WHERE parent_id IS NULL;
CREATE UNIQUE INDEX acquisition_named ON mymedia.acquisition_record(parent_id,relation) WHERE entry_key IS NULL AND position IS NULL;
CREATE UNIQUE INDEX acquisition_member ON mymedia.acquisition_record(parent_id,md5(entry_key)) WHERE entry_key IS NOT NULL;
CREATE UNIQUE INDEX acquisition_position ON mymedia.acquisition_record(parent_id,position) WHERE position IS NOT NULL;
CREATE INDEX acquisition_children ON mymedia.acquisition_record(parent_id);
CREATE INDEX acquisition_lookup ON mymedia.acquisition_record(relation,model);

CREATE TABLE mymedia.acquisition_property (
    record_id uuid NOT NULL REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    ordinal integer NOT NULL CHECK(ordinal>0),
    path text[] NOT NULL,
    kind text NOT NULL CHECK(kind IN ('object','array','null','number','boolean','string')),
    string_value text,
    number_value numeric,
    boolean_value boolean,
    PRIMARY KEY(record_id,ordinal),
    CHECK ((kind='number')=(number_value IS NOT NULL)
       AND (kind='string')=(string_value IS NOT NULL)
       AND (kind='boolean')=(boolean_value IS NOT NULL))
);

CREATE TABLE mymedia.acquisition_control (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    av_source text,
    interval_minutes bigint,
    live boolean
);

CREATE TABLE mymedia.acquisition_show (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    kind text,
    title text,
    original_title text,
    reference text,
    source text,
    image text,
    release_date text,
    season bigint,
    bgm bigint,
    total bigint,
    year bigint,
    day bigint,
    first_episode bigint,
    last_episode bigint,
    wait bigint,
    max_count bigint,
    ceiling bigint,
    due bigint,
    enabled boolean,
    notify boolean,
    automatic boolean,
    upgrade boolean,
    renew boolean,
    upcoming boolean,
    updated numeric
);

CREATE TABLE mymedia.acquisition_feed (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    url text,
    episode_offset bigint
);

CREATE TABLE mymedia.acquisition_person (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    kind text,
    name text,
    role text,
    reference text,
    credit_filter text,
    error text,
    recorded_at bigint,
    added bigint,
    enabled boolean,
    include_fc2 boolean,
    full_credits boolean
);

CREATE TABLE mymedia.acquisition_status (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    error text,
    reason text,
    retry_at bigint,
    confirmed_total bigint,
    display_total bigint,
    total bigint,
    latest bigint,
    gap_offset bigint,
    finished boolean,
    backfill_pending boolean,
    available boolean,
    selected boolean,
    recorded_at numeric,
    changed numeric,
    local_check numeric
);

CREATE TABLE mymedia.acquisition_download (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    subscription_key text,
    tag text,
    kind text,
    title text,
    state text,
    url text,
    path text,
    reference text,
    hash text,
    expected_hash text,
    parent_tag text,
    movie_id text,
    error text,
    transfer_detail text,
    previous_transfer text,
    downloader text,
    comparison text,
    english text,
    phase text,
    reason text,
    release_group text,
    resolution text,
    subtitle text,
    replaced text,
    later_state text,
    episode_number bigint,
    number bigint,
    eta bigint,
    seeders bigint,
    size bigint,
    ep bigint,
    file_index bigint,
    switches bigint,
    retry bigint,
    attempts bigint,
    submitted_at bigint,
    stopped_at bigint,
    parked_until bigint,
    parks bigint,
    searches bigint,
    retry_after bigint,
    stage_wait_since bigint,
    delivery_retries bigint,
    verification_retries bigint,
    linked_bgm bigint,
    stopping boolean,
    resuming boolean,
    slow_stop boolean,
    switch_requested boolean,
    manual boolean,
    partial_transfer boolean,
    selecting boolean,
    rebalance boolean,
    qb_offered boolean,
    failed boolean,
    delivery boolean,
    partial boolean,
    monthly boolean,
    empty boolean,
    ani_b_t boolean,
    tracker_checked boolean,
    recorded_at numeric,
    progress numeric,
    speed numeric,
    score numeric,
    published numeric
);

CREATE TABLE mymedia.acquisition_receipt (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    url text,
    path text,
    organized_path text,
    tag text,
    title text,
    backup text,
    recorded_at bigint,
    device numeric,
    score numeric
);

CREATE TABLE mymedia.acquisition_version (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    title text,
    source text,
    medium text,
    codec text,
    color text,
    subtitles text,
    digest text,
    audio text,
    depth text,
    height bigint,
    width bigint,
    size bigint,
    bitrate bigint,
    seeders bigint,
    duration numeric
);

CREATE TABLE mymedia.acquisition_xunlei (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    id text,
    digest text,
    dest text,
    status text,
    recorded_at bigint
);

CREATE TABLE mymedia.acquisition_file (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    path text,
    name text,
    digest text,
    title text,
    file_index bigint,
    size bigint,
    episode_number bigint,
    number bigint,
    episode bigint,
    wanted boolean,
    progress numeric
);

CREATE TABLE mymedia.acquisition_watch (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    kind text,
    since bigint,
    last bigint,
    window_seconds bigint,
    bytes bigint,
    rate bigint,
    recorded_at bigint
);

CREATE TABLE mymedia.acquisition_quality (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    month text,
    active text,
    owner text,
    release text,
    checked bigint,
    upgraded bigint,
    failed bigint,
    recheck_started bigint,
    recheck_total bigint
);

CREATE TABLE mymedia.acquisition_attempt (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    reference text,
    reason text,
    downloader text,
    release text,
    transfer_detail text,
    previous_transfer text,
    recorded_at bigint,
    count bigint,
    submitted_at bigint,
    stopped_at bigint,
    retry_since bigint
);

CREATE TABLE mymedia.acquisition_event (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    text text,
    recorded_at bigint
);

CREATE TABLE mymedia.acquisition_credential (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    access_key text,
    max_count bigint
);

CREATE TABLE mymedia.acquisition_revision (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    tag text,
    recorded_at bigint
);

CREATE TABLE mymedia.acquisition_selection (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    kind text,
    title text,
    reference text,
    digest text,
    path text,
    name text,
    english text,
    original_title text,
    alias text,
    root text,
    season bigint,
    episode bigint,
    episode_number bigint,
    file_index bigint,
    size bigint,
    year bigint
);

CREATE TABLE mymedia.acquisition_decision (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    title text,
    url text,
    reason text,
    state text,
    source text,
    episode_number bigint,
    recorded_at bigint,
    size bigint,
    episode bigint,
    accepted boolean,
    score numeric
);

CREATE TABLE mymedia.acquisition_metadata (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    title text,
    original_title text,
    image text,
    summary text,
    reference text,
    original text,
    date text,
    poster text,
    recorded_at bigint,
    total bigint,
    year bigint,
    season bigint,
    bgm bigint,
    upcoming boolean
);

CREATE TABLE mymedia.acquisition_comparison (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    detail text,
    recorded_at bigint
);

CREATE INDEX acquisition_subscription_lookup ON mymedia.acquisition_show(kind,reference,season);
CREATE INDEX acquisition_subscription_bgm ON mymedia.acquisition_show(bgm);
CREATE INDEX acquisition_poll ON mymedia.acquisition_status(retry_at);
CREATE INDEX acquisition_download_owner ON mymedia.acquisition_download(subscription_key,episode_number);
CREATE INDEX acquisition_download_tag ON mymedia.acquisition_download(tag);
CREATE INDEX acquisition_download_hash ON mymedia.acquisition_download(expected_hash);
CREATE INDEX acquisition_download_state ON mymedia.acquisition_download(state,parked_until);
CREATE INDEX acquisition_delivery ON mymedia.acquisition_receipt(organized_path) WHERE organized_path IS NOT NULL;
CREATE INDEX acquisition_events ON mymedia.acquisition_event(recorded_at);
CREATE INDEX acquisition_scheduled ON mymedia.acquisition_record(model,number_value)
    WHERE model IN ('retry_at','available_at','cooldown_until');
CREATE VIEW mymedia.acquisition_schedule AS
SELECT entry_key AS work_key,model AS action,number_value AS due_at
FROM mymedia.acquisition_record
WHERE model IN ('retry_at','available_at','cooldown_until') AND shape='number';
CREATE VIEW mymedia.acquisition_transfers AS
SELECT parent.relation AS queue, slot.entry_key AS task_key,slot.position, d.*
FROM mymedia.acquisition_download d
JOIN mymedia.acquisition_record slot ON slot.id=d.record_id
JOIN mymedia.acquisition_record parent ON parent.id=slot.parent_id;
