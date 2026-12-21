ALTER TABLE mymedia.settings
  ADD COLUMN completion_mode text NOT NULL DEFAULT 'next'
    CHECK (completion_mode IN ('next','stop','exit','one','loop','shuffle')),
  ADD COLUMN subtitle_mode text NOT NULL DEFAULT 'zh' CHECK (subtitle_mode IN ('zh','off'));
