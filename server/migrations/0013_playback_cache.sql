ALTER TABLE mymedia.settings
    ADD COLUMN playback_cache_mode text NOT NULL DEFAULT 'memory'
        CHECK (playback_cache_mode IN ('memory', 'disk', 'hybrid')),
    ADD COLUMN playback_cache_mib integer NOT NULL DEFAULT 128
        CHECK (playback_cache_mib BETWEEN 16 AND 2048);
