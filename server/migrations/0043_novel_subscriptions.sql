CREATE TABLE mymedia.novel_subscription (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    title text NOT NULL CHECK (title <> ''),
    source_url text NOT NULL UNIQUE,
    links_selector text NOT NULL,
    body_selector text NOT NULL,
    reverse_order boolean NOT NULL DEFAULT false,
    enabled boolean NOT NULL DEFAULT true,
    finished boolean NOT NULL DEFAULT false,
    checked_at timestamptz,
    next_check timestamptz NOT NULL DEFAULT now(),
    last_error text NOT NULL DEFAULT '',
    lease uuid,
    lease_until timestamptz,
    retry_offset integer NOT NULL DEFAULT 0 CHECK (retry_offset >= 0),
    revision bigint NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((lease IS NULL) = (lease_until IS NULL))
);

CREATE INDEX novel_due ON mymedia.novel_subscription(next_check) WHERE enabled AND NOT finished;

CREATE TABLE mymedia.novel_chapter (
    book_id uuid NOT NULL REFERENCES mymedia.novel_subscription(id) ON DELETE CASCADE,
    source_key text NOT NULL,
    position integer NOT NULL CHECK (position > 0),
    title text NOT NULL,
    body text NOT NULL CHECK (body <> ''),
    PRIMARY KEY (book_id, source_key),
    UNIQUE (book_id, position) DEFERRABLE INITIALLY DEFERRED
);
