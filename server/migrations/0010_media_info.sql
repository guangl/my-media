-- NULL means the next scan must probe this legacy entry once.
ALTER TABLE mymedia.catalog ADD COLUMN media_info jsonb;
UPDATE mymedia.schema_version SET version=10 WHERE singleton;
