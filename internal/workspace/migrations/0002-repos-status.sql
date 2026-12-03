-- Keep missing repositories registered so a restored path can be reopened.

ALTER TABLE repos ADD COLUMN status TEXT NOT NULL DEFAULT 'active';
ALTER TABLE repos ADD COLUMN missing_at INTEGER;