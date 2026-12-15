CREATE TABLE mymedia.segment_analysis (
 item_id uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 version text NOT NULL,
 peer_id uuid NOT NULL REFERENCES mymedia.catalog ON DELETE CASCADE,
 peer_version text NOT NULL,
 status text NOT NULL CHECK(status IN ('queued','running','done','failed')),
 updated timestamptz NOT NULL DEFAULT now(),
 lease uuid,
 candidates jsonb NOT NULL DEFAULT '[]'
);
CREATE INDEX segment_queue ON mymedia.segment_analysis(updated) WHERE status IN ('queued','running');
UPDATE mymedia.schema_version SET version=14 WHERE singleton;
