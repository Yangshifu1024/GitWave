//! Replay confirmed todos against fixed commits before publishing a ref.
use std::path::Path;

use git2::{Index, Oid, Repository};

use super::{
    collect_index_conflicts, combined_message, commit_signature, map_git_err, message_for,
    replay_conflict, replay_error_message, validate_first_action, AppError,
    InteractiveRebaseAction, InteractiveRebaseTodo, Result,
};
use crate::domain::error_codes::git::FS_ERROR;

mod attributes;
use attributes::{AttributeObservations, IgnoredAttributes};

#[derive(Debug)]
pub enum RebaseReplay {
    Complete {
        tip: Oid,
    },
    Paused {
        tip: Oid,
        remaining: Vec<InteractiveRebaseTodo>,
    },
    AutoAborted {
        reason: String,
    },
}

pub(crate) struct CalculatedReplay {
    pub(crate) outcome: RebaseReplay,
    attributes: Option<AttributeObservations>,
}

impl CalculatedReplay {
    pub(crate) fn verify_attributes(&self) -> Result<()> {
        if let Some(attributes) = &self.attributes {
            attributes.verify()?;
        }
        Ok(())
    }
}

pub(crate) fn calculate_replay(
    repo: &Repository,
    starting_tip: Oid,
    todos: &[InteractiveRebaseTodo],
) -> Result<CalculatedReplay> {
    let first = todos
        .iter()
        .find(|todo| todo.action != InteractiveRebaseAction::Drop);
    validate_first_action(first)?;
    resume_replay(repo, starting_tip, todos)
}

pub(crate) fn resume_replay(
    repo: &Repository,
    starting_tip: Oid,
    todos: &[InteractiveRebaseTodo],
) -> Result<CalculatedReplay> {
    let active: Vec<_> = todos
        .iter()
        .filter(|todo| todo.action != InteractiveRebaseAction::Drop)
        .collect();
    repo.find_commit(starting_tip)?;
    if active.is_empty() {
        return Ok(CalculatedReplay {
            outcome: RebaseReplay::Complete { tip: starting_tip },
            attributes: None,
        });
    }
    let scratch = tempfile::tempdir().map_err(|error| {
        AppError::unknown_with(
            FS_ERROR,
            format!("create rebase directory: {error}"),
            &[("error", error.to_string())],
        )
    })?;
    let mut ignored = IgnoredAttributes::new(repo, scratch.path())?;
    let outcome = replay_sequence(repo, starting_tip, &active, scratch.path(), &mut ignored)?;
    Ok(CalculatedReplay {
        outcome,
        attributes: Some(ignored.observations),
    })
}

fn replay_sequence(
    repo: &Repository,
    starting_tip: Oid,
    active: &[&InteractiveRebaseTodo],
    scratch: &Path,
    ignored: &mut IgnoredAttributes<'_>,
) -> Result<RebaseReplay> {
    use InteractiveRebaseAction::{Edit, Fixup, Squash};

    let mut tip = starting_tip;
    for (index, todo) in active.iter().enumerate() {
        // A fresh handle keeps the selected repo's config and object database.
        // Merge attributes come from the candidate parent's index instead of
        // the user's current checkout. `false` keeps the workdir change local
        // to this handle. The fresh handle also discards any attribute cache.
        let mut view = Repository::open(repo.path())?;
        view.set_workdir(scratch, false)?;
        let head = view.find_commit(tip)?;
        let head_tree = head.tree()?;
        let mut attributes = Index::new()?;
        attributes.read_tree(&head_tree)?;
        view.set_index(&mut attributes)?;
        let commit = view.find_commit(todo.oid.parse()?)?;
        ignored.prepare(&head_tree, &commit)?;
        let mut next_index = match view.cherrypick_commit(&commit, &head, 0, None) {
            Ok(index) => index,
            Err(error) => {
                return Ok(RebaseReplay::AutoAborted {
                    reason: replay_error_message(&map_git_err(error)),
                })
            }
        };
        let conflicts = collect_index_conflicts(&next_index)?;
        if !conflicts.is_empty() {
            return Ok(RebaseReplay::AutoAborted {
                reason: replay_error_message(&replay_conflict(commit.id(), &conflicts)),
            });
        }
        let tree = view.find_tree(next_index.write_tree_to(&view)?)?;
        let signature = commit_signature(&view)?;
        tip = if matches!(todo.action, Squash | Fixup) {
            let parents = (0..head.parent_count())
                .map(|index| head.parent(index))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let parents: Vec<_> = parents.iter().collect();
            let message = combined_message(todo, &head, &commit);
            view.commit(None, &signature, &signature, &message, &tree, &parents)?
        } else {
            let message = message_for(todo, &commit);
            view.commit(None, &signature, &signature, &message, &tree, &[&head])?
        };
        if todo.action == Edit {
            let remaining = active[index + 1..]
                .iter()
                .map(|todo| (*todo).clone())
                .collect();
            return Ok(RebaseReplay::Paused { tip, remaining });
        }
    }
    Ok(RebaseReplay::Complete { tip })
}
