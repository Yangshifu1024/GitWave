use super::ai_prompts::{
    ai_safe_diff_files, append_diff_patch, build_explain_user_prompt, build_pr_user_prompt,
    parse_palette_intent, split_pr_text, with_repo_rules,
};
use super::ai_providers::{ollama_probe_allowed, resolve_ai_chain, should_failover};
use super::network_settings::validate_and_store_proxy_settings;
use super::workspaces::read_workspace_transfer;
use super::*;
use crate::domain::app_settings::{ProxyMode, ProxySettings};
use crate::domain::diff::{DiffLineKind, FileDiff};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::history::PrCommit;
use crate::domain::stash::StashAction;
use crate::domain::workspace::{RepoRef, RepoStatus, Workspace, WorkspaceSettings};
use crate::infrastructure::git::diff::DiffSummary;
use crate::infrastructure::git::remote::{PullOptions, PushRequest};
use crate::infrastructure::git::tag::create_tag as infra_create_tag;
use crate::infrastructure::persistence::{SqliteAppSettingsRepo, SqliteWorkspaceRepo};
use gitwave_git::backend as git2;
use std::sync::{Arc, Mutex};

mod history_remote_transport;
mod preview_transport;

use crate::domain::diff::{DiffHunk, DiffLine};
use crate::infrastructure::persistence::migrations;
use rusqlite::Connection;
use std::{fs, path::Path};

mod ai_policies;
mod catalog;
mod checkout;
mod history;
mod history_rewrite;
mod merge_rebase;
mod network_settings;
mod reference_management;
mod synchronization;
mod tags;
mod working_copy;

pub(in crate::application) fn fresh_ctx() -> AppContext {
    let conn = Connection::open_in_memory().expect("in-memory sqlite");
    migrations::apply(&conn).expect("migrations");
    let app_settings = SqliteAppSettingsRepo::open_in_memory().expect("in-memory app settings");
    AppContext::new(
        Arc::new(Mutex::new(SqliteWorkspaceRepo::new(conn))),
        Arc::new(Mutex::new(app_settings)),
    )
}

fn workspace_fixture(name: &str) -> (AppContext, Workspace) {
    let ctx = fresh_ctx();
    let workspace = create_workspace(&ctx, name.to_owned()).unwrap();
    (ctx, workspace)
}

fn add_fixture_repo(ctx: &AppContext, workspace: &Workspace, path: &Path) -> RepoRef {
    add_local_repo(ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap()
}

fn cherry_pick_fixture() -> (std::path::PathBuf, git2::Repository, git2::Oid, git2::Oid) {
    let (path, repo) = build_linear_repo(2);
    let source = repo.refname_to_id("HEAD").unwrap();
    let base = repo.find_commit(source).unwrap().parent_id(0).unwrap();
    repo.reference("refs/heads/pick-source", source, false, "fixture")
        .unwrap();
    repo.reset(
        &repo.find_object(base, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();
    (path, repo, source, base)
}

fn cleanup(path: &std::path::Path) {
    let _ = fs::remove_dir_all(path);
}

use crate::infrastructure::git::test_helpers::{
    build_linear_repo, init_empty_repo, make_commit, write_and_stage,
};

fn uc_sig() -> git2::Signature<'static> {
    git2::Signature::now("Test", "test@local").unwrap()
}

fn stage_paths_for_checkout_fixture(repo: &git2::Repository, path: &str) {
    let mut index = repo.index().unwrap();
    index.add_path(std::path::Path::new(path)).unwrap();
    index.write().unwrap();
}
