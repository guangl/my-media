-- Resolve the logical cut through catalog at read time so renames keep bookmarks.
CREATE TABLE mymedia.bookmark (
    id uuid PRIMARY KEY,
    item_id uuid NOT NULL REFERENCES mymedia.catalog,
    start_seconds float8 NOT NULL CHECK(start_seconds >= 0 AND start_seconds < 'Infinity'),
    end_seconds float8 NOT NULL CHECK(end_seconds = 0 OR
        (end_seconds > start_seconds AND end_seconds < 'Infinity')),
    name text NOT NULL DEFAULT '',
    note text NOT NULL DEFAULT '',
    revision integer NOT NULL DEFAULT 1,
    removed boolean NOT NULL DEFAULT false,
    created timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX bookmark_item ON mymedia.bookmark(item_id, start_seconds, id) WHERE NOT removed;
CREATE INDEX bookmark_recent ON mymedia.bookmark(created DESC, id DESC) WHERE NOT removed;
UPDATE mymedia.schema_version SET version=8 WHERE singleton;
