-- Adopt the new default for sessions still using the original memory policy.
ALTER TABLE mymedia.settings ALTER COLUMN playback_cache_mib SET DEFAULT 1024;
UPDATE mymedia.settings SET playback_cache_mib = 1024
WHERE playback_cache_mode = 'memory' AND playback_cache_mib = 128;
