-- Historical reviews and explicit frame checks never opt into translation.
ALTER TABLE mymedia.subtitle_job ADD COLUMN auto_fill boolean NOT NULL DEFAULT false;
