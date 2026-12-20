-- Give each writer its own row so independent scans and progress reports
-- never wait on a shared cache counter. Changes become visible at commit.
CREATE TABLE mymedia.read_revision (
    writer integer PRIMARY KEY,
    revision bigint NOT NULL
);
CREATE FUNCTION mymedia.invalidate_reads() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF current_setting('mymedia.reads_dirty', true) IS DISTINCT FROM 'yes' THEN
        INSERT INTO mymedia.read_revision VALUES (pg_backend_pid(), txid_current())
        ON CONFLICT (writer) DO UPDATE SET revision = excluded.revision;
        PERFORM set_config('mymedia.reads_dirty', 'yes', true);
    END IF;
    RETURN NULL;
END $$;

DO $$
DECLARE relation text;
BEGIN
    FOREACH relation IN ARRAY ARRAY['catalog','library','guide','playlist','favorite','resume','play_session'] LOOP
        EXECUTE format('CREATE TRIGGER invalidate_reads AFTER INSERT OR UPDATE OR DELETE ON mymedia.%I
            FOR EACH ROW EXECUTE FUNCTION mymedia.invalidate_reads()',relation);
        EXECUTE format('CREATE TRIGGER invalidate_truncate AFTER TRUNCATE ON mymedia.%I
            FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_reads()',relation);
    END LOOP;
END $$;
