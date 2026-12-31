-- The staged file has its final identity before the atomic rename. Its
-- identity and that of the old file are ordered children of this record.
CREATE TABLE mymedia.acquisition_switch (
    record_id uuid PRIMARY KEY REFERENCES mymedia.acquisition_record(id) ON DELETE CASCADE,
    item_id text NOT NULL UNIQUE,
    path text NOT NULL,
    fingerprint text NOT NULL,
    tag text NOT NULL,
    restoring boolean NOT NULL,
    old_position numeric CHECK (old_position >= 0),
    new_position numeric CHECK (new_position >= 0),
    CHECK ((old_position IS NULL) = (new_position IS NULL))
);
ALTER TABLE mymedia.play_session ADD COLUMN superseded boolean NOT NULL DEFAULT false;
ALTER TABLE mymedia.acquisition_revision ADD COLUMN mapped boolean;
