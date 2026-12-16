ALTER TABLE mymedia.file_digest ADD COLUMN allocated bigint;
CREATE TABLE mymedia.duplicate_ignore (
 library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
 series text NOT NULL, year text NOT NULL,
 PRIMARY KEY(library_id,series,year)
);
CREATE TABLE mymedia.media_sample (
 item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 library_id uuid NOT NULL REFERENCES mymedia.library ON DELETE CASCADE,
 fingerprint text NOT NULL, duration double precision NOT NULL,
 signature jsonb NOT NULL, peers jsonb NOT NULL
);
CREATE INDEX sample_duration ON mymedia.media_sample(library_id,duration);
CREATE TABLE mymedia.bangumi_relations (
 subject text PRIMARY KEY, entries jsonb NOT NULL, updated timestamptz NOT NULL DEFAULT now()
);
CREATE VIEW mymedia.related_anime AS
 SELECT b.subject, r.id, r.title, r.relation
 FROM mymedia.bangumi_relations b
 CROSS JOIN LATERAL jsonb_to_recordset(b.entries) r(id text,title text,relation text);
CREATE INDEX catalog_bangumi ON mymedia.catalog(external_id)
 WHERE provider='bangumi' AND NOT removed;
