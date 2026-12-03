use std::{path::Path, sync::Arc};

use gitwave_core::application::{
    AppContext, branch_checkout as checkout, branch_create as create, branch_delete as delete,
    branch_rename as rename,
};
use gitwave_core::domain::{
    branch::{BranchInfo, BranchKind},
    error::{AppError, Result},
    workspace::RepoRef,
};
use gitwave_core::infrastructure::git::git2_adapter;
use nsh_base::{SelectValue, TreeItem, alert_dialog, button, dialog, tree};
use nsh_core::{element::input, prelude::*};

const LOCAL: &str = "group:local";
const REMOTES: &str = "group:remotes";

enum Edit {
    Create(create::CreatePlan),
    Rename(rename::RenamePlan),
}

#[derive(Clone, Copy)]
struct Branches {
    context: Signal<Option<AppContext>>,
    entries: Signal<Vec<BranchInfo>>,
    repo: Signal<Option<RepoRef>>,
    selected_commit: Signal<Option<String>>,
    notice: Signal<SharedString>,
    busy: Signal<bool>,
    selected: Signal<Option<SharedString>>,
    edit: Signal<Option<Arc<Edit>>>,
    captured_repo: Signal<Option<RepoRef>>,
    name: Signal<String>,
}

impl Branches {
    fn selected_branch(self) -> Option<BranchInfo> {
        let id = self.selected.get_untracked()?;
        self.entries.with_untracked(|entries| {
            entries
                .iter()
                .find(|branch| branch_id(branch) == id.as_ref())
                .cloned()
        })
    }

    fn checkout(self, on_change: impl Fn() + Clone + 'static) {
        if let Some(entry) = self.selected_branch().filter(|entry| !entry.is_current)
            && let Some(repo) = self.repo.get_untracked()
        {
            self.run(repo, Operation::Checkout(entry), on_change);
        }
    }

    fn locate(self, id: &SharedString, on_locate: impl Fn(String)) {
        self.selected.set(Some(id.clone()));
        if let Some(branch) = self.selected_branch() {
            on_locate(branch.last_commit_sha);
        }
    }

    fn can_checkout(self) -> bool {
        let selected = self.selected.get();
        self.entries.with(|entries| {
            entries.iter().any(|branch| {
                !branch.is_current && selected.as_deref() == Some(branch_id(branch).as_str())
            })
        })
    }

    fn begin_edit(self, renaming: bool) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let branch = self.selected_branch();
        let from = self.selected_commit.get_untracked();
        let captured = repo.clone();
        self.busy.set(true);
        spawn(async move {
            let result = blocking(move || -> Result<Edit> {
                if renaming {
                    let entry = branch
                        .filter(|entry| entry.kind == BranchKind::Local)
                        .ok_or_else(|| {
                            AppError::unknown(
                                "git.branch.selection_required",
                                "Select a local branch.",
                            )
                        })?;
                    let plan = rename::prepare_rename(
                        &context,
                        &repo.workspace_id,
                        &repo.id,
                        &entry.name,
                    )?;
                    Ok(Edit::Rename(plan))
                } else {
                    let from = match from {
                        Some(sha) => sha,
                        None => {
                            let local = git2_adapter::open_local(Path::new(&repo.path))?;
                            local.head()?.peel_to_commit()?.id().to_string()
                        }
                    };
                    let plan =
                        create::prepare_create(&context, &repo.workspace_id, &repo.id, &from)?;
                    Ok(Edit::Create(plan))
                }
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&captured) {
                return;
            }
            match result {
                Ok(Ok(edit)) => {
                    let name = match &edit {
                        Edit::Rename(plan) => plan.local_name().to_owned(),
                        Edit::Create(_) => String::new(),
                    };
                    self.name.set(name);
                    self.captured_repo.set(Some(captured));
                    self.edit.set(Some(Arc::new(edit)));
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn close_edit(self) {
        self.edit.set(None);
        self.captured_repo.set(None);
    }

    fn apply_edit(self, on_change: impl Fn() + Clone + 'static) {
        let Some((edit, repo)) = self
            .edit
            .get_untracked()
            .zip(self.captured_repo.get_untracked())
        else {
            return;
        };
        let name = self.name.get_untracked().trim().to_owned();
        if name.is_empty() || self.busy.get_untracked() {
            return;
        }
        self.close_edit();
        self.run(repo, Operation::Edit { edit, name }, on_change);
    }

    fn delete(self, on_change: impl Fn() + Clone + 'static) {
        let Some(entry) = self
            .selected_branch()
            .filter(|branch| branch.kind == BranchKind::Local && !branch.is_current)
        else {
            return;
        };
        let Some(repo) = self.repo.get_untracked() else {
            return;
        };
        let answer = alert_dialog()
            .title("Delete branch?")
            .description(format!("Delete the local branch {}?", entry.name))
            .cancel("cancel", "Cancel")
            .destructive("delete", "Delete Branch")
            .close_on_escape(true)
            .show();
        spawn(async move {
            match answer.await {
                Ok(answer) if answer.action.as_deref() == Some("delete") => {
                    self.run(repo, Operation::Delete(entry), on_change)
                }
                Ok(_) => {}
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn run(self, repo: RepoRef, operation: Operation, on_change: impl Fn() + Clone + 'static) {
        if self.busy.get_untracked() || !self.is_current(&repo) {
            return;
        }
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        self.busy.set(true);
        self.notice.set(operation.progress().into());
        let captured = repo.clone();
        spawn(async move {
            let result = blocking(move || operation.run(&context, &repo)).await;
            self.busy.set(false);
            if !self.is_current(&captured) {
                return;
            }
            match result {
                Ok(Ok(Outcome::Done(message))) => {
                    self.notice.set(message.into());
                    on_change();
                }
                Ok(Ok(Outcome::Confirm(plan))) => self.confirm_checkout(captured, plan, on_change),
                Ok(Err(error)) => {
                    self.notice.set(error.to_string().into());
                    on_change();
                }
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn confirm_checkout(
        self,
        repo: RepoRef,
        plan: Box<checkout::CheckoutPlan>,
        on_change: impl Fn() + Clone + 'static,
    ) {
        self.notice
            .set("Local changes need attention before switching branches.".into());
        let answer = alert_dialog()
            .title("Switch with local changes?")
            .description(format!(
                "There are {} local changes. Choose what to do before switching to {}.",
                plan.change_count(),
                plan.local_name(),
            ))
            .cancel("cancel", "Cancel")
            .action("stash", "Stash and Switch")
            .destructive("discard", "Discard and Switch")
            .close_on_escape(true)
            .show();
        spawn(async move {
            let answer = answer.await;
            if !self.is_current(&repo) {
                return;
            }
            let choice = match answer {
                Ok(answer) => match answer.action.as_deref() {
                    Some("stash") => checkout::CheckoutChoice::StashAndSwitch,
                    Some("discard") => checkout::CheckoutChoice::Discard,
                    _ => {
                        self.notice.set("Branch switch canceled.".into());
                        return;
                    }
                },
                Err(error) => {
                    self.notice.set(error.to_string().into());
                    return;
                }
            };
            self.run(repo, Operation::ConfirmCheckout(plan, choice), on_change);
        });
    }

    fn is_current(self, captured: &RepoRef) -> bool {
        self.repo.with_untracked(|current| {
            current.as_ref().is_some_and(|repo| {
                repo.id == captured.id
                    && repo.workspace_id == captured.workspace_id
                    && repo.path == captured.path
            })
        })
    }

    fn local_selected(self, allow_current: bool) -> bool {
        let selected = self.selected.get();
        self.entries.with(|branches| {
            branches.iter().any(|branch| {
                selected.as_deref() == Some(branch_id(branch).as_str())
                    && branch.kind == BranchKind::Local
                    && (allow_current || !branch.is_current)
            })
        })
    }
}

enum Operation {
    Checkout(BranchInfo),
    Edit { edit: Arc<Edit>, name: String },
    Delete(BranchInfo),
    ConfirmCheckout(Box<checkout::CheckoutPlan>, checkout::CheckoutChoice),
}

enum Outcome {
    Done(String),
    Confirm(Box<checkout::CheckoutPlan>),
}

impl Operation {
    fn progress(&self) -> &'static str {
        match self {
            Self::Checkout(_) | Self::ConfirmCheckout(..) => "Switching branch…",
            Self::Edit { edit, .. } => match edit.as_ref() {
                Edit::Create(_) => "Creating branch…",
                Edit::Rename(_) => "Renaming branch…",
            },
            Self::Delete(_) => "Deleting branch…",
        }
    }

    fn run(self, context: &AppContext, selected: &RepoRef) -> Result<Outcome> {
        let workspace = &selected.workspace_id;
        let repo_id = &selected.id;
        let message = match self {
            Self::Checkout(entry) => {
                use checkout::{CheckoutBlock, CheckoutPreparation};
                match checkout::prepare_checkout_at_tip(
                    context,
                    workspace,
                    repo_id,
                    entry.kind,
                    &entry.name,
                    &entry.last_commit_sha,
                )? {
                    CheckoutPreparation::Current => format!("Already on {}", entry.name),
                    CheckoutPreparation::Blocked { reason, .. } => {
                        let message: String = match reason {
                            CheckoutBlock::Merge => "Finish or abort the merge first.".into(),
                            CheckoutBlock::Rebase => "Finish or abort the rebase first.".into(),
                            CheckoutBlock::Worktree(name) => {
                                format!("Branch is checked out in worktree {name}.")
                            }
                            CheckoutBlock::Unmerged => {
                                "Resolve the conflicting files first.".into()
                            }
                            CheckoutBlock::Operation => {
                                "Finish the current Git operation first.".into()
                            }
                        };
                        return Err(AppError::unknown("git.branch.checkout_blocked", message));
                    }
                    CheckoutPreparation::Ready(plan) if plan.change_count() > 0 => {
                        return Ok(Outcome::Confirm(plan));
                    }
                    CheckoutPreparation::Ready(plan) => {
                        let branch = checkout::checkout_clean(context, &plan)?;
                        format!("Switched to {}", branch.local_name)
                    }
                }
            }
            Self::ConfirmCheckout(plan, choice) => {
                let outcome =
                    checkout::checkout_dirty(context, &plan, choice, "GitWave branch switch")?;
                match outcome.stash {
                    checkout::CheckoutStash::Kept(error) => format!(
                        "Switched to {}. Changes are still in the stash: {error}",
                        outcome.branch.local_name
                    ),
                    _ => format!("Switched to {}", outcome.branch.local_name),
                }
            }
            Self::Edit { edit, name } => match edit.as_ref() {
                Edit::Create(plan) => {
                    create::create_prepared(context, plan, &name)?;
                    format!("Created {name}")
                }
                Edit::Rename(plan) => {
                    rename::rename_prepared(context, plan, &name)?;
                    format!("Renamed {} to {name}", plan.local_name())
                }
            },
            Self::Delete(entry) => {
                let plan = delete::prepare_delete_at_tip(
                    context,
                    workspace,
                    repo_id,
                    &entry.name,
                    &entry.last_commit_sha,
                )?;
                delete::delete_prepared(context, &plan)?;
                format!("Deleted {}", entry.name)
            }
        };
        Ok(Outcome::Done(message))
    }
}

pub(crate) struct BranchInputs {
    pub context: Signal<Option<AppContext>>,
    pub entries: Signal<Vec<BranchInfo>>,
    pub repo: Signal<Option<RepoRef>>,
    pub selected_commit: Signal<Option<String>>,
    pub notice: Signal<SharedString>,
    pub busy: Signal<bool>,
}

pub(crate) fn panel(
    inputs: BranchInputs,
    on_locate: impl Fn(String) + Clone + 'static,
    on_change: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let BranchInputs {
        context,
        entries,
        repo,
        selected_commit,
        notice,
        busy,
    } = inputs;
    let state = Branches {
        context,
        entries,
        repo,
        selected_commit,
        notice,
        busy,
        selected: signal(None),
        edit: signal_with(None, SignalEquals::Never),
        captured_repo: signal(None),
        name: signal(String::new()),
    };
    effect(move || {
        let _ = repo.get();
        state.selected.set(None);
        state.close_edit();
    });
    let checkout = on_change.clone();
    let locate = on_locate.clone();
    let delete = on_change.clone();
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(text("Branches"))
                .child(
                    button()
                        .child(text("+"))
                        .accessibility_label("New Branch")
                        .disabled(move || state.busy.get() || state.repo.with(Option::is_none))
                        .on_press(move || state.begin_edit(false)),
                ),
        )
        .child(
            tree()
                .accessibility_label("Branches")
                .items(move || state.entries.with(|entries| branches_tree(entries)))
                .default_expanded(vec![SharedString::from(LOCAL)])
                .selected(move || SelectValue::from(state.selected.get()))
                .on_selected_change(move |id: &SharedString| state.locate(id, &locate))
                .on_action(move |id: &SharedString| state.locate(id, &on_locate))
                .flex_1(),
        )
        .child(
            view()
                .flex_row()
                .gap_1()
                .child(
                    button()
                        .child(text("Checkout"))
                        .disabled(move || state.busy.get() || !state.can_checkout())
                        .on_press(move || state.checkout(checkout.clone())),
                )
                .child(
                    button()
                        .child(text("Rename"))
                        .disabled(move || state.busy.get() || !state.local_selected(true))
                        .on_press(move || state.begin_edit(true)),
                )
                .child(
                    button()
                        .child(text("Delete"))
                        .disabled(move || state.busy.get() || !state.local_selected(false))
                        .on_press(move || state.delete(delete.clone())),
                ),
        )
        .child(dynamic(move || {
            state
                .edit
                .with(Option::is_some)
                .then(|| edit_dialog(state, on_change.clone()))
        }))
}

fn edit_dialog(state: Branches, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
    let title = if matches!(state.edit.get_untracked().as_deref(), Some(Edit::Rename(_))) {
        "Rename Branch"
    } else {
        "New Branch"
    };
    let submit = on_change.clone();
    dialog()
        .label(title)
        .on_cancel(move || state.close_edit())
        .child(
            view()
                .gap_3()
                .p_4()
                .child(text(title))
                .child(
                    input()
                        .label("Branch name")
                        .placeholder("Branch name")
                        .value(state.name)
                        .on_change(move |name: &str| state.name.set(name.to_owned()))
                        .on_submit(move |_: &str| state.apply_edit(submit.clone())),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(
                            button()
                                .child(text("Cancel"))
                                .on_press(move || state.close_edit()),
                        )
                        .child(
                            button()
                                .child(text("Save"))
                                .disabled(move || {
                                    state.busy.get()
                                        || state.name.with(|name| name.trim().is_empty())
                                })
                                .on_press(move || state.apply_edit(on_change.clone())),
                        ),
                ),
        )
}

fn branch_id(branch: &BranchInfo) -> String {
    let prefix = match branch.kind {
        BranchKind::Local => "local:",
        BranchKind::Remote => "remote:",
    };
    format!("{prefix}{}", branch.name)
}

fn branches_tree(entries: &[BranchInfo]) -> Vec<TreeItem> {
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for branch in entries {
        let label = if branch.is_current {
            format!("{} (HEAD)", branch.name)
        } else {
            branch.name.clone()
        };
        let item = TreeItem::new(branch_id(branch), label);
        match branch.kind {
            BranchKind::Local => local.push(item),
            BranchKind::Remote => remote.push(item),
        }
    }
    let mut groups = Vec::new();
    if !local.is_empty() {
        groups.push(TreeItem::new(LOCAL, "Local").children(local));
    }
    if !remote.is_empty() {
        groups.push(TreeItem::new(REMOTES, "Remotes").children(remote));
    }
    groups
}
