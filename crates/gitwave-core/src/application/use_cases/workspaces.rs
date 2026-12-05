//! Workspace lifecycle, selection and transfer.

use super::repositories::add_local_repo;
use super::AppContext;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::workspace::{RenamedWorkspace, Workspace, WorkspaceSettings, WorkspaceSummary};

fn new_workspace_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("ws-{nanos:x}")
}

pub(super) fn new_repo_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("r-{nanos:x}")
}

pub(super) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ─── Workspace use cases (Sprint 1) ────────────────────────────────────────

pub fn create_workspace(ctx: &AppContext, name: String) -> Result<Workspace> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(AppError::protocol(
            codes::usecases::WORKSPACE_NAME_EMPTY,
            "workspace name cannot be empty",
        ));
    }
    let now = now_unix();
    let ws = Workspace {
        id: new_workspace_id(),
        name: trimmed.to_string(),
        repos: Vec::new(),
        settings: WorkspaceSettings::default(),
        last_active_repo_id: None,
        created_at: now,
        updated_at: now,
    };
    ctx.workspace_repo().create(&ws)?;
    Ok(ws)
}

pub fn list_workspaces(ctx: &AppContext) -> Result<Vec<WorkspaceSummary>> {
    ctx.workspace_repo().list_summaries()
}

pub fn rename_workspace(
    ctx: &AppContext,
    id: String,
    new_name: String,
) -> Result<RenamedWorkspace> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(AppError::protocol(
            codes::usecases::WORKSPACE_NAME_EMPTY,
            "workspace name cannot be empty",
        ));
    }
    let updated_at = ctx.workspace_repo().rename(&id, trimmed)?;
    Ok(RenamedWorkspace {
        id,
        name: trimmed.to_owned(),
        updated_at,
    })
}

pub fn delete_workspace(ctx: &AppContext, id: String) -> Result<()> {
    ctx.workspace_repo().delete(&id)
}

pub fn get_workspace(ctx: &AppContext, id: String) -> Result<Workspace> {
    ctx.workspace_repo().get(&id)?.ok_or_else(|| {
        AppError::protocol_with(
            codes::usecases::WORKSPACE_NOT_FOUND,
            format!("workspace not found: {id}"),
            &[("id", id.clone())],
        )
    })
}

pub fn update_workspace_settings(
    ctx: &AppContext,
    id: String,
    mut settings: WorkspaceSettings,
) -> Result<()> {
    let provider = settings.ai_provider.as_deref().unwrap_or("");
    if !provider.is_empty() && !matches!(provider, "openai" | "anthropic" | "ollama") {
        return Err(AppError::protocol_with(
            codes::usecases::AI_PROVIDER_UNSUPPORTED,
            format!("unsupported ai_provider: {provider}"),
            &[("provider", provider.to_string())],
        ));
    }
    for fb in &settings.ai_failover {
        if !matches!(fb.provider.as_str(), "openai" | "anthropic" | "ollama") {
            return Err(AppError::protocol_with(
                codes::usecases::AI_FAILOVER_PROVIDER_UNSUPPORTED,
                format!("unsupported ai_failover provider: {}", fb.provider),
                &[("provider", fb.provider.clone())],
            ));
        }
    }
    // A blank template means "use the built-in default", not "empty system
    // prompt" — normalize on save so consumers can unwrap directly.
    let templates = &mut settings.prompt_templates;
    for template in [
        &mut templates.commit,
        &mut templates.conflict,
        &mut templates.pr,
    ] {
        if template.as_deref().map(str::trim) == Some("") {
            *template = None;
        }
    }
    ctx.workspace_repo().update_settings(&id, &settings)
}

pub fn set_active_repo(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: Option<String>,
) -> Result<()> {
    ctx.workspace_repo()
        .set_active_repo(&workspace_id, repo_id.as_deref())
}

pub fn set_repo_ai_offline(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    offline: bool,
) -> Result<()> {
    ctx.workspace_repo()
        .set_repo_offline(workspace_id, repo_id, offline)
}

/// Payload shape of a `.gitwave-workspace.json` transfer file (S6).
#[derive(serde::Serialize, serde::Deserialize)]
pub struct WorkspaceTransfer {
    pub version: u32,
    pub name: String,
    /// Repo filesystem paths. Keys/API keys are intentionally excluded —
    /// secrets never leave the machine through import/export.
    pub repos: Vec<String>,
}

/// Export a workspace (name + repo paths) as a transfer JSON file (S6).
pub fn export_workspace(ctx: &AppContext, workspace_id: &str, dest_path: &str) -> Result<String> {
    let json = workspace_export_json(ctx, workspace_id)?;
    std::fs::write(dest_path, json).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::TRANSFER_WRITE_FAILED,
            format!("write transfer file: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    Ok(dest_path.to_string())
}

/// Serialize the shared transfer payload for a desktop file publisher.
pub fn workspace_export_json(ctx: &AppContext, workspace_id: &str) -> Result<String> {
    let ws = get_workspace(ctx, workspace_id.to_string())?;
    let transfer = WorkspaceTransfer {
        version: 1,
        name: ws.name.clone(),
        repos: ws.repos.iter().map(|r| r.path.clone()).collect(),
    };
    serde_json::to_string_pretty(&transfer).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::TRANSFER_SERIALIZE_FAILED,
            format!("serialize workspace: {e}"),
            &[("error", e.to_string())],
        )
    })
}

/// Import a transfer JSON file: creates a new workspace and re-adds every
/// repo path that currently exists on disk. Missing paths are skipped and
/// reported so the user can relink them later (W3 relink covers that).
pub fn import_workspace(
    ctx: &AppContext,
    src_path: &str,
    new_name: Option<String>,
) -> Result<WorkspaceSummary> {
    let workspace = import_workspace_with_repos(ctx, src_path, new_name)?;
    Ok(WorkspaceSummary {
        id: workspace.id,
        name: workspace.name,
        last_active_repo_id: workspace.last_active_repo_id,
        updated_at: workspace.updated_at,
    })
}

/// Import a transfer file and return the workspace plus the repository rows it saved.
pub fn import_workspace_with_repos(
    ctx: &AppContext,
    src_path: &str,
    new_name: Option<String>,
) -> Result<Workspace> {
    let raw = read_workspace_transfer(src_path).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::TRANSFER_READ_FAILED,
            format!("read transfer file: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    let transfer: WorkspaceTransfer = serde_json::from_str(&raw).map_err(|e| {
        AppError::protocol_with(
            codes::usecases::TRANSFER_INVALID,
            format!("invalid transfer file: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    if transfer.version != 1 {
        return Err(AppError::protocol_with(
            codes::usecases::TRANSFER_VERSION_UNSUPPORTED,
            format!("unsupported transfer file version: {}", transfer.version),
            &[("version", transfer.version.to_string())],
        ));
    }
    let name = new_name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or(transfer.name.clone());
    let mut ws = create_workspace(ctx, name)?;

    let mut missing = 0usize;
    for path in transfer.repos {
        if std::path::Path::new(&path).join(".git").exists()
            && let Ok(repo) = add_local_repo(ctx, ws.id.clone(), path)
        {
            ws.repos.push(repo);
            continue;
        }
        missing += 1;
    }
    if missing > 0 {
        eprintln!("workspace import skipped {missing} missing repo path(s)");
    }
    Ok(ws)
}

pub(super) fn read_workspace_transfer(path: &str) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind, Read};

    const MAX_TRANSFER_BYTES: u64 = 64 * 1024 * 1024;
    let too_large = || {
        Error::new(
            ErrorKind::InvalidData,
            "The workspace transfer exceeds 64 MiB",
        )
    };
    let require_file = |metadata: std::fs::Metadata| {
        if metadata.is_file() {
            Ok(())
        } else {
            Err(Error::new(
                ErrorKind::InvalidInput,
                "The transfer must be a regular file",
            ))
        }
    };
    require_file(std::fs::metadata(path)?)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // A path replaced by a FIFO between stat and open must not block the dialog.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    let length = metadata.len();
    require_file(metadata)?;
    if length > MAX_TRANSFER_BYTES {
        return Err(too_large());
    }
    let mut text = String::new();
    file.take(MAX_TRANSFER_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_TRANSFER_BYTES {
        return Err(too_large());
    }
    Ok(text)
}
