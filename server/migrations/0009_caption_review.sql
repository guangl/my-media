-- Version zero only recorded possible Han characters, without a verdict.
ALTER TABLE mymedia.subtitle_job ADD COLUMN review_version smallint NOT NULL DEFAULT 0;
