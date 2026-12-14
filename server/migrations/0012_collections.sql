-- Provider data is shared by language. Local membership never modifies catalog identity.
CREATE TABLE mymedia.collection_source (
  external_id text NOT NULL, language text NOT NULL,
  title text NOT NULL, poster text NOT NULL, backdrop text NOT NULL, summary text NOT NULL,
  parts jsonb NOT NULL, updated timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY(external_id,language)
);
CREATE TABLE mymedia.collection_settings (
  library_id uuid PRIMARY KEY REFERENCES mymedia.library ON DELETE CASCADE,
  revision bigint NOT NULL DEFAULT 0, collapsed boolean NOT NULL DEFAULT true,
  edits jsonb NOT NULL DEFAULT '{}'
);
CREATE TABLE mymedia.deep_schedule (
  library_id uuid PRIMARY KEY REFERENCES mymedia.library ON DELETE CASCADE,
  days integer NOT NULL CHECK(days IN (0,1,7)), due timestamptz,
  rate integer NOT NULL CHECK(rate BETWEEN 1 AND 3),
  revision bigint NOT NULL DEFAULT 1
);
ALTER TABLE mymedia.deep_check ADD COLUMN automatic boolean NOT NULL DEFAULT false;
UPDATE mymedia.schema_version SET version=12 WHERE singleton;
