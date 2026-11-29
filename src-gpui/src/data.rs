//! Access to a v0.12.2 Workspace database selected for the preview.
use std::path::Path;
use std::sync::{Arc, Mutex};

use gitwave_core::application::{AppContext, get_workspace, list_workspaces};
use gitwave_core::domain::workspace::{RepoRef, RepoStatus, Workspace};
use gitwave_core::infrastructure::git::git2_adapter::open_local;
use gitwave_core::infrastructure::persistence::{SqliteAppSettingsRepo, SqliteWorkspaceRepo};
use rusqlite::{Connection, OpenFlags};

pub struct Catalog {
    pub context: AppContext,
    pub workspaces: Vec<Workspace>,
}

pub fn open(path: &Path) -> anyhow::Result<Catalog> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let context = AppContext::new(
        Arc::new(Mutex::new(SqliteWorkspaceRepo::new(connection))),
        Arc::new(Mutex::new(SqliteAppSettingsRepo::open_in_memory()?)),
    );
    let workspaces = list_workspaces(&context)?
        .into_iter()
        .map(|summary| get_workspace(&context, summary.id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Catalog {
        context,
        workspaces,
    })
}

/// Check the same on-disk condition as list_repos without writing to the supplied catalog.
pub fn repo_status(path: &str) -> RepoStatus {
    if open_local(Path::new(path)).is_ok() {
        RepoStatus::Active
    } else {
        RepoStatus::Missing
    }
}

pub fn restored_repo(repos: &[RepoRef], target: Option<&str>) -> Option<usize> {
    repos
        .iter()
        .position(|r| r.status == RepoStatus::Active && Some(r.id.as_str()) == target)
        .or_else(|| repos.iter().position(|r| r.status == RepoStatus::Active))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitwave_core::application::create_workspace;
    use gitwave_core::infrastructure::persistence::migrations;

    #[test]
    fn restore_uses_stable_ids_and_skips_missing_repositories() {
        let repo = |id: &str, status| RepoRef {
            id: id.into(),
            workspace_id: "ws".into(),
            path: id.into(),
            nickname: None,
            settings_override: None,
            status,
            missing_since: None,
            added_at: 0,
        };
        let repos = [
            repo("lost", RepoStatus::Missing),
            repo("atlas", RepoStatus::Active),
            repo("beacon", RepoStatus::Active),
        ];
        assert_eq!(restored_repo(&repos, Some("beacon")), Some(2));
        for target in [Some("lost"), Some("deleted"), None] {
            assert_eq!(restored_repo(&repos, target), Some(1));
        }
        assert_eq!(restored_repo(&repos[..1], Some("lost")), None);
        assert_eq!(restored_repo(&[], None), None);
    }

    #[test]
    fn opening_a_copy_cannot_create_or_modify_a_workspace_database() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("state.db");
        assert!(open(&path).is_err());
        assert!(!path.exists());

        let connection = Connection::open(&path).unwrap();
        migrations::apply(&connection).unwrap();
        drop(connection);
        let catalog = open(&path).unwrap();
        assert!(catalog.workspaces.is_empty());
        assert!(create_workspace(&catalog.context, "unexpected".into()).is_err());
        assert!(open(&path).unwrap().workspaces.is_empty());
    }
}
