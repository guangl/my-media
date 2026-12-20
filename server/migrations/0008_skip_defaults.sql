ALTER TABLE mymedia.settings
  ADD COLUMN opening text NOT NULL DEFAULT 'first' CHECK (opening IN ('off','manual','auto','first')),
  ADD COLUMN ending text NOT NULL DEFAULT 'first' CHECK (ending IN ('off','manual','auto','first'));
