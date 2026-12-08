-- Keep repository entries when their local directories go missing.

ALTER TABLE repos ADD COLUMN status TEXT NOT NULL DEFAULT 'active';
ALTER TABLE repos ADD COLUMN missing_at INTEGER;
