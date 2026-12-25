-- A wake-up carries no data. Workers always re-read committed state, including
-- after reconnect. PostgreSQL coalesces identical signals in one transaction.
CREATE FUNCTION mymedia.wake_worker() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('mymedia_workers', TG_TABLE_NAME);
    RETURN NULL;
END
$$;

CREATE TRIGGER wake_index AFTER INSERT ON mymedia.outbox
    FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();
CREATE TRIGGER wake_delivery AFTER INSERT OR UPDATE OF due ON mymedia.notice
    FOR EACH ROW WHEN (NEW.due IS NOT NULL) EXECUTE FUNCTION mymedia.wake_worker();
CREATE TRIGGER wake_watcher AFTER INSERT OR DELETE OR UPDATE OF roots, rules, retired ON mymedia.library
    FOR EACH STATEMENT EXECUTE FUNCTION mymedia.wake_worker();
