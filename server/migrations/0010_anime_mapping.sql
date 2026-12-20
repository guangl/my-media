-- open-ani/bangumi-tmdb (CC BY 4.0). Never replace local identifications on sync.
CREATE TABLE mymedia.anime_mapping_release (
    singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
    revision text NOT NULL, generated_at timestamptz NOT NULL,
    synced_at timestamptz NOT NULL DEFAULT now(),
    subjects integer NOT NULL CHECK(subjects>0), episodes integer NOT NULL CHECK(episodes>0)
);
CREATE TABLE mymedia.anime_subject (
    bangumi integer PRIMARY KEY CHECK(bangumi>0),
    targets jsonb NOT NULL CHECK(jsonb_array_length(targets)>0)
);
CREATE TABLE mymedia.anime_episode (
    bangumi_episode integer PRIMARY KEY CHECK(bangumi_episode>0),
    bangumi integer NOT NULL REFERENCES mymedia.anime_subject,
    targets jsonb NOT NULL CHECK(jsonb_array_length(targets)>0)
);
CREATE INDEX anime_episode_subject ON mymedia.anime_episode(bangumi);
CREATE INDEX anime_episode_tmdb ON mymedia.anime_episode
    (((targets->0->>'id')::integer),((targets->0->>'season')::integer),((targets->0->>'episode')::integer))
    WHERE targets->0->>'type'='tv' AND jsonb_array_length(targets)=1;
CREATE TABLE mymedia.anime_identification (
    item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
    fingerprint text NOT NULL, bangumi_episode integer NOT NULL CHECK(bangumi_episode>0),
    air date NOT NULL
);
