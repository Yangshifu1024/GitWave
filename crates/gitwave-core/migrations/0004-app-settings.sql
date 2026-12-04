-- Store one JSON value per global setting so individual settings can evolve
-- without a schema change.

CREATE TABLE app_settings (
    key TEXT PRIMARY KEY NOT NULL,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
