//! Read and update the exact working copy reviewed by the desktop workbench.

use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git::MERGE_TARGET_CHANGED,
        working_copy::{FileChange, WorkingCopy},
        workspace::RepoRef,
    },
    infrastructure::git::{
        conflict, diff_preview, git2_adapter::open_local,
        interactive_rebase::interactive_rebase_paused, partial, working_copy,
    },
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use super::{CommitTarget, DiffPreview, LineCounts, PatchPreview, PatchSelection, TextConflict};

pub fn read_conflict(target: &RepoRef, path: &str) -> Result<TextConflict> {
    conflict::read_text_conflict(&open_local(Path::new(&target.path))?, path)
}

#[derive(PartialEq, Eq)]
pub struct Snapshot {
    pub status: WorkingCopy,
    pub target: CommitTarget,
    pub conflicts: Vec<String>,
    pub merging: bool,
    pub rebase_paused: bool,
    pub can_commit: bool,
}

impl Snapshot {
    pub fn can_amend(&self) -> bool {
        self.can_commit
            && !self.merging
            && self.conflicts.is_empty()
            && self.status.head_message.is_some()
    }
}

pub fn read_status(
    repository: &RepoRef,
    include_line_counts: bool,
) -> Result<(Snapshot, LineCounts)> {
    let repo = open_local(Path::new(&repository.path))?;
    let conflicts = conflict::list_conflicts(&repo)?
        .into_iter()
        .map(|file| file.path)
        .collect::<Vec<_>>();
    let mut status = working_copy::status(&repo, &repository.id)?;
    let conflicted: HashSet<_> = conflicts.iter().map(String::as_str).collect();
    status
        .files
        .retain(|file| !conflicted.contains(file.path.as_str()));
    let target = working_copy::commit_target(&repo)?;
    let merging = conflict::is_merge_in_progress(&repo);
    let counts = if include_line_counts {
        working_copy::line_counts(&repo, &status.files).unwrap_or_default()
    } else {
        HashMap::new()
    };
    Ok((
        Snapshot {
            status,
            target,
            conflicts,
            merging,
            rebase_paused: interactive_rebase_paused(&repo),
            can_commit: working_copy::can_commit(&repo),
        },
        counts,
    ))
}

pub fn read_diff(
    repository: &RepoRef,
    file: &FileChange,
) -> Result<(DiffPreview, Option<PatchPreview>)> {
    let repo = open_local(Path::new(&repository.path))?;
    let preview = diff_preview::preview(
        &repo,
        Some(&file.path),
        Some(file.staged),
        None,
        None,
        false,
    )?;
    let index_patch = (!preview.truncated)
        .then(|| partial::preview(&repo, &file.path, file.staged).ok())
        .flatten();
    Ok((preview, index_patch))
}

pub enum Write {
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Discard(Vec<String>),
    Partial {
        file: FileChange,
        selection: PatchSelection,
    },
    Resolve {
        source: Arc<TextConflict>,
        text: String,
    },
    Commit {
        message: String,
        expected: CommitTarget,
        amend: Option<(String, String)>,
    },
    AbortMerge(CommitTarget),
}

pub fn write_repository(repository: &RepoRef, write: Write) -> Result<Option<String>> {
    let repo = open_local(Path::new(&repository.path))?;
    match write {
        Write::Stage(paths) => working_copy::stage_paths(&repo, &paths).map(|()| None),
        Write::Unstage(paths) => working_copy::unstage_paths(&repo, &paths).map(|()| None),
        Write::Discard(paths) => {
            working_copy::discard_worktree_changes(&repo, &paths).map(|()| None)
        }
        Write::Partial { file, selection } => {
            partial::apply(&repo, &file.path, file.staged, selection).map(|()| None)
        }
        Write::Resolve { source, text } => {
            conflict::resolve_text_conflict(&repo, &source, &text).map(|()| None)
        }
        Write::Commit {
            message,
            expected,
            amend,
        } => if let Some((branch, head)) = amend {
            working_copy::amend_reviewed(&repo, &message, &branch, &head, &expected)
        } else {
            working_copy::commit_at(&repo, &message, &expected)
        }
        .map(Some),
        Write::AbortMerge(expected) => {
            if !conflict::is_merge_in_progress(&repo)
                || working_copy::commit_target(&repo)? != expected
            {
                return Err(AppError::version_conflict(
                    MERGE_TARGET_CHANGED,
                    "The merge changed. Review the refreshed state before aborting.",
                ));
            }
            conflict::abort_merge_preserving_worktree(&repo).map(|()| None)
        }
    }
}
