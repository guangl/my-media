-- Run once in an isolated MyMedia database, inside a transaction.
CREATE SCHEMA mymedia;
CREATE TABLE mymedia.publish_state (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    watermark bigint NOT NULL DEFAULT 0 CHECK (watermark >= 0)
);
INSERT INTO mymedia.publish_state DEFAULT VALUES;
CREATE TABLE mymedia.outbox (
    event_id uuid PRIMARY KEY,
    object_id uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    operation text NOT NULL CHECK (operation IN ('upsert', 'delete')),
    queued_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    published bigint UNIQUE CHECK (published > 0),
    UNIQUE (object_id,revision)
);
CREATE INDEX outbox_pending ON mymedia.outbox(queued_at,event_id) WHERE published IS NULL;

-- One publisher at a time. Mark rows and advance the watermark atomically.
CREATE FUNCTION mymedia.publish_batch(batch_limit integer) RETURNS bigint
LANGUAGE plpgsql AS $$
DECLARE
    last_seq bigint;
    affected bigint;
BEGIN
    IF batch_limit IS NULL OR batch_limit NOT BETWEEN 1 AND 1000 THEN
        RAISE EXCEPTION 'batch size must be between 1 and 1000';
    END IF;
    SELECT watermark INTO STRICT last_seq FROM mymedia.publish_state WHERE singleton FOR UPDATE;
    WITH pending AS (
        SELECT event_id,queued_at FROM mymedia.outbox
        WHERE published IS NULL ORDER BY queued_at,event_id LIMIT batch_limit
    ), numbered AS (
        SELECT event_id,row_number() OVER (ORDER BY queued_at,event_id) AS seq FROM pending
    )
    UPDATE mymedia.outbox o SET published = last_seq+n.seq
    FROM numbered n WHERE o.event_id=n.event_id;
    GET DIAGNOSTICS affected = ROW_COUNT;
    IF affected > 0 THEN
        UPDATE mymedia.publish_state SET watermark=last_seq+affected WHERE singleton;
    END IF;
    RETURN last_seq+affected;
END $$;
