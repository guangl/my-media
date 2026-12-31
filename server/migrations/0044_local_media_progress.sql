-- Scans rebuild catalog_content. Keep the cursor on the stable item so edits
-- and moves preserve it even as the indexed chapters/pages are recreated.
CREATE TABLE mymedia.local_media_progress (
    item_id uuid PRIMARY KEY REFERENCES mymedia.catalog_item(id) ON DELETE CASCADE,
    version bigint NOT NULL CHECK (version > 0),
    unit_index integer NOT NULL CHECK (unit_index BETWEEN 0 AND 19999),
    position_ms bigint NOT NULL CHECK (position_ms >= 0),
    fraction double precision NOT NULL CHECK (fraction BETWEEN 0 AND 1),
    CHECK (position_ms = 0 OR fraction = 0)
);

-- Delivery and progress updates must agree on what is currently readable.
CREATE VIEW mymedia.local_media_source AS
SELECT c.id, c.revision, c.root, c.path, c.fingerprint, c.probe_duration, l.kind
FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
WHERE l.kind IN ('music','novel','comic')
  AND NOT l.retired AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
  AND NOT c.removed AND NOT c.held AND c.problem='' AND c.missing_since IS NULL
  AND c.claim IS NULL AND (c.refresh_at IS NULL OR c.refresh_at>now())
  AND EXISTS (SELECT FROM mymedia.catalog_content t WHERE t.item_id=c.id AND t.position=1);
