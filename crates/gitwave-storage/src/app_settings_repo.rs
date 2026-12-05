//! App-level global settings persistence (F013).
//!
//! `app_settings` is a flat key → JSON-blob store for configuration that is
//! not Workspace-scoped (first use: proxy settings). It uses its OWN SQLite
//! connection to `state.db` — the workspace repo owns the primary one and
//! rusqlite connections are not shareable; WAL mode makes multi-connection
//! access safe. Migrations are idempotent, so re-running them here is a
//! no-op.

use rusqlite::{Connection, params};

use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes as codes;

/// Storage abstraction for app-level settings. Same `Send`-not-`Sync`
/// rationale as [`super::workspace_repo::WorkspaceRepository`].
pub trait AppSettingsRepository: Send {
    fn get(&self, key: &str) -> Result<Option<String>>;
    fn set(&self, key: &str, value_json: &str) -> Result<()>;

    /// Install an initial value without replacing a saved preference.
    fn set_default(&self, key: &str, value_json: &str) -> Result<()>;

    /// Publish a value only if the row still matches the caller's snapshot.
    /// An expected value of `None` requires the row to be absent.
    fn compare_and_set(&self, key: &str, expected: Option<&str>, value_json: &str) -> Result<bool>;
}

/// SQLite-backed `AppSettingsRepository`.
pub struct SqliteAppSettingsRepo {
    conn: Connection,
}

impl SqliteAppSettingsRepo {
    /// Open a second connection to `<state_dir>/state.db` (WAL makes this
    /// safe alongside the workspace repo's connection).
    pub fn open() -> Result<Self> {
        Ok(Self {
            conn: super::sqlite::open()?,
        })
    }

    /// Open application settings in a caller-selected GitWave state database.
    pub fn open_at(path: &std::path::Path) -> Result<Self> {
        Ok(Self {
            conn: super::sqlite::open_at(path)?,
        })
    }

    /// Seed compatible profile settings without replacing newer choices.
    pub fn seed_defaults(
        &self,
        values: &[(&str, String)],
        workspace_key: &str,
        repo_selections: &[(String, String)],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction().map_err(map_sqlite_err)?;
        {
            let updated_at = now_unix();
            if !repo_selections.is_empty() {
                let mut restore = tx.prepare_cached(
                    "UPDATE workspaces SET last_active_repo_id = ?1, updated_at = ?2 \
                     WHERE id = ?3 AND EXISTS (SELECT 1 FROM repos WHERE id = ?1 AND workspace_id = ?3) \
                     AND NOT EXISTS (SELECT 1 FROM app_settings WHERE key = ?4)",
                ).map_err(map_sqlite_err)?;
                for (workspace, repo) in repo_selections {
                    restore
                        .execute(params![repo, updated_at, workspace, workspace_key])
                        .map_err(map_sqlite_err)?;
                }
            }
            let mut insert = tx
                .prepare_cached(
                    "INSERT INTO app_settings(key,value_json,updated_at) VALUES(?1,?2,?3) \
                 ON CONFLICT(key) DO NOTHING",
                )
                .map_err(map_sqlite_err)?;
            for (key, json) in values {
                insert
                    .execute(params![key, json, updated_at])
                    .map_err(map_sqlite_err)?;
            }
        }
        tx.commit().map_err(map_sqlite_err)
    }

    /// In-memory store for the fallback path (disk state unavailable).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().map_err(|e| {
            AppError::unknown_with(
                codes::infra::SQLITE_ERROR,
                format!("sqlite: {e}"),
                &[("error", e.to_string())],
            )
        })?;
        super::migrations::apply(&conn)?;
        Ok(Self { conn })
    }
}

impl AppSettingsRepository for SqliteAppSettingsRepo {
    fn get(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT value_json FROM app_settings WHERE key = ?1")
            .map_err(map_sqlite_err)?;
        let mut rows = stmt.query([key]).map_err(map_sqlite_err)?;
        match rows.next().map_err(map_sqlite_err)? {
            Some(row) => Ok(Some(row.get(0).map_err(map_sqlite_err)?)),
            None => Ok(None),
        }
    }

    fn set(&self, key: &str, value_json: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO app_settings (key, value_json, updated_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, \
                 updated_at = excluded.updated_at",
                params![key, value_json, now_unix()],
            )
            .map_err(map_sqlite_err)?;
        Ok(())
    }

    fn set_default(&self, key: &str, value_json: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO app_settings(key,value_json,updated_at) VALUES(?1,?2,?3) \
                 ON CONFLICT(key) DO NOTHING",
                params![key, value_json, now_unix()],
            )
            .map_err(map_sqlite_err)?;
        Ok(())
    }

    fn compare_and_set(&self, key: &str, expected: Option<&str>, value_json: &str) -> Result<bool> {
        let updated_at = now_unix();
        let changed = match expected {
            Some(expected) => self.conn.execute(
                "UPDATE app_settings SET value_json = ?2, updated_at = ?3 \
                 WHERE key = ?1 AND value_json = ?4",
                params![key, value_json, updated_at, expected],
            ),
            None => self.conn.execute(
                "INSERT INTO app_settings(key, value_json, updated_at) VALUES(?1, ?2, ?3) \
                 ON CONFLICT(key) DO NOTHING",
                params![key, value_json, updated_at],
            ),
        };
        changed.map(|rows| rows == 1).map_err(map_sqlite_err)
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn map_sqlite_err(e: rusqlite::Error) -> AppError {
    AppError::unknown_with(
        codes::infra::SQLITE_ERROR,
        format!("sqlite: {e}"),
        &[("error", e.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_repo() -> SqliteAppSettingsRepo {
        SqliteAppSettingsRepo::open_in_memory().expect("in-memory app settings repo")
    }

    #[test]
    fn missing_key_is_none() {
        let repo = memory_repo();
        assert_eq!(repo.get("proxy").expect("get"), None);
    }

    #[test]
    fn set_then_get_roundtrips_and_overwrites() {
        let repo = memory_repo();
        repo.set("proxy", r#"{"mode":"manual"}"#).expect("set");
        repo.set("proxy", r#"{"mode":"off"}"#).expect("set again");
        assert_eq!(
            repo.get("proxy").expect("get"),
            Some(r#"{"mode":"off"}"#.to_string())
        );
    }
}
