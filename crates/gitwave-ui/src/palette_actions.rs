use gitwave_core::{
    application::{
        AppContext,
        branch_checkout::{CheckoutPreparation, checkout_clean, prepare_checkout_at_tip},
        use_cases::{PaletteIntent, selected_repo_path},
    },
    domain::{
        branch::BranchKind,
        error::{AppError, Result},
        error_codes::usecases,
        workspace::RepoRef,
    },
    infrastructure::git::{branch, history::resolve_ref_oid, stash, tag},
};
use nsh_core::t;

pub(crate) enum Outcome {
    Locate(String),
    Explain(String),
    CreatedBranch(String),
    CheckedOut(String),
    CreatedTag(String),
    Stashed,
}

impl Outcome {
    pub(crate) fn notice(self) -> Option<String> {
        Some(match self {
            Self::CreatedBranch(name) => t!("status.createdBranch", name = name),
            Self::CheckedOut(name) => t!("status.checkedOut", name = name),
            Self::CreatedTag(name) => t!("status.createdTag", name = name),
            Self::Stashed => t!("status.changesStashed"),
            Self::Locate(_) | Self::Explain(_) => return None,
        })
    }
}

fn repository_changed(repo: &RepoRef) -> AppError {
    AppError::protocol_with(
        usecases::REPO_NOT_FOUND,
        "The selected repository changed",
        &[("id", repo.id.clone())],
    )
}

pub(crate) fn apply(
    context: &AppContext,
    selected: &RepoRef,
    intent: &PaletteIntent,
) -> Result<Outcome> {
    let path = selected_repo_path(context, &selected.workspace_id, &selected.id)?;
    if path != selected.path {
        return Err(repository_changed(selected));
    }
    let mut repo = context.open_repo(&path)?;
    let param = |key: &str| {
        intent.params[key]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let name = param("name").unwrap_or_default();
    match intent.action.as_str() {
        "locate_commit" | "explain_commit" => {
            let sha = resolve_ref_oid(&repo, param("sha").unwrap_or_default())?.to_string();
            Ok(if intent.action == "locate_commit" {
                Outcome::Locate(sha)
            } else {
                Outcome::Explain(sha)
            })
        }
        "create_branch" => {
            let tip = resolve_ref_oid(&repo, param("from").unwrap_or("HEAD"))?;
            branch::create_branch(&repo, name, &tip.to_string(), false)?;
            Ok(Outcome::CreatedBranch(name.to_owned()))
        }
        "checkout_branch" => {
            let tip = resolve_ref_oid(&repo, &format!("refs/heads/{name}"))?.to_string();
            match prepare_checkout_at_tip(
                context,
                &selected.workspace_id,
                &selected.id,
                BranchKind::Local,
                name,
                &tip,
            )? {
                CheckoutPreparation::Current => Ok(Outcome::CheckedOut(name.to_owned())),
                CheckoutPreparation::Blocked { reason, .. } => {
                    Err(crate::ui::checkout_blocked(reason))
                }
                CheckoutPreparation::Ready(plan) => {
                    if plan.repo_path() != path {
                        return Err(repository_changed(selected));
                    }
                    if plan.change_count() > 0 {
                        return Err(AppError::protocol(
                            "git.branch.checkout_blocked",
                            "Stash or commit working copy changes before switching branches.",
                        ));
                    }
                    Ok(Outcome::CheckedOut(
                        checkout_clean(context, &plan)?.local_name,
                    ))
                }
            }
        }
        "create_tag" => {
            let target = param("sha")
                .map(|sha| resolve_ref_oid(&repo, sha).map(|oid| oid.to_string()))
                .transpose()?;
            tag::create_tag(&repo, name, target.as_deref(), None)?;
            Ok(Outcome::CreatedTag(name.to_owned()))
        }
        "stash_changes" => {
            stash::save_stash(&mut repo, param("message"), true)?;
            Ok(Outcome::Stashed)
        }
        _ => Err(AppError::protocol(
            usecases::PALETTE_ACTION_FORBIDDEN,
            "This action is unavailable in the command palette",
        )),
    }
}
