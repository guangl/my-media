-- Private movie credits use library-local IDs, independent of the current spelling.
-- The host links existing items after startup using the library's reviewed aliases.
CREATE TABLE mymedia.av_actress (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    library_id uuid NOT NULL REFERENCES mymedia.library(id) ON DELETE CASCADE,
    r18_id bigint CHECK (r18_id > 0),
    display_name text NOT NULL CHECK (display_name <> ''),
    name_rank smallint NOT NULL CHECK (name_rank BETWEEN 0 AND 2),
    UNIQUE (library_id, r18_id)
);

-- Translations are searchable. Only original or explicitly mapped spellings
-- can establish an identity. Homonyms are legal, including source aliases.
CREATE TABLE mymedia.av_actress_alias (
    actress_id uuid NOT NULL REFERENCES mymedia.av_actress(id) ON DELETE CASCADE,
    name text NOT NULL CHECK (name <> ''),
    identity_name boolean NOT NULL,
    PRIMARY KEY (actress_id, name)
);
CREATE INDEX actress_alias_lookup ON mymedia.av_actress_alias (lower(name),actress_id);

CREATE TABLE mymedia.av_actress_item (
    item_id uuid NOT NULL REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position > 0),
    actress_id uuid NOT NULL REFERENCES mymedia.av_actress(id),
    original_name text NOT NULL CHECK (original_name <> ''),
    PRIMARY KEY (item_id, position)
);
CREATE INDEX actress_works ON mymedia.av_actress_item(actress_id,item_id);
