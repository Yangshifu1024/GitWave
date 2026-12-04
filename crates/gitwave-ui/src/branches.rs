use std::{path::Path, sync::Arc};

use checkout::merge::{MergePlan, prepare_merge};
use gitwave_core::application::{
    AppContext, branch_checkout as checkout, branch_create as create, branch_delete as delete,
    branch_rename as rename, branch_tracking as tracking,
};
use gitwave_core::domain::{
    branch::{BranchInfo, BranchKind},
    error::{AppError, Result},
    workspace::RepoRef,
};
use gitwave_core::infrastructure::git::git2_adapter;
use nsh_base::{
    SelectItem, SelectValue, TreeEntry, TreeItem, context_menu, menu_item, menu_separator, tree,
};
use nsh_core::{prelude::*, t};

use crate::operation_log::{OperationLog, State as LogState};

const LOCAL: &str = "group:local";
const REMOTES: &str = "group:remotes";
const KEEP_UPSTREAM: &str = "keep";
const CLEAR_UPSTREAM: &str = "clear";

#[derive(Clone, Copy)]
enum EditRequest {
    Create,
    Rename,
    Tracking,
}

enum Edit {
    Create(create::CreatePlan),
    Rename(rename::RenamePlan),
    Tracking(tracking::TrackingPlan),
}

#[derive(Clone, Copy)]
pub(crate) struct Branches {
    owner: Owner,
    confirmations: crate::confirmation::Confirmations,
    context: Signal<Option<AppContext>>,
    entries: Signal<Vec<BranchInfo>>,
    repo: Signal<Option<RepoRef>>,
    selected_commit: Signal<Option<String>>,
    notice: Signal<SharedString>,
    busy: Signal<bool>,
    log: OperationLog,
    selected: Signal<Option<SharedString>>,
    edit: Signal<Option<Arc<Edit>>>,
    captured_repo: Signal<Option<RepoRef>>,
    name: Signal<String>,
}

impl Branches {
    pub(crate) fn new(
        inputs: BranchInputs,
        confirmations: crate::confirmation::Confirmations,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            confirmations,
            context: inputs.context,
            entries: inputs.entries,
            repo: inputs.repo,
            selected_commit: inputs.selected_commit,
            notice: inputs.notice,
            busy: inputs.busy,
            log: inputs.log,
            selected: signal(None),
            edit: signal_with(None, SignalEquals::Never),
            captured_repo: signal(None),
            name: signal(String::new()),
        };
        effect(move || {
            let _ = state.repo.get();
            state.selected.set(None);
            state.close_edit();
        });
        state
    }

    pub(crate) fn open_new(self) {
        self.begin_edit(EditRequest::Create);
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        dynamic(move || {
            self.edit
                .with(Option::is_some)
                .then(|| edit_dialog(self, on_change.clone()))
        })
    }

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

    fn merge(self, on_change: impl Fn() + Clone + 'static) {
        let Some(source) = self
            .selected_branch()
            .filter(|branch| branch.kind == BranchKind::Local && !branch.is_current)
        else {
            return;
        };
        let current = self.entries.with_untracked(|entries| {
            entries
                .iter()
                .find(|branch| branch.kind == BranchKind::Local && branch.is_current)
                .cloned()
        });
        if let Some((current, repo)) = current.zip(self.repo.get_untracked()) {
            self.run(repo, Operation::PrepareMerge { current, source }, on_change);
        }
    }

    fn locate(self, id: &SharedString, on_locate: impl Fn(String)) {
        self.selected.set(Some(id.clone()));
        if let Some(branch) = self.selected_branch() {
            on_locate(branch.last_commit_sha);
        }
    }

    fn begin_edit(self, request: EditRequest) {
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
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || -> Result<Edit> {
                if !matches!(request, EditRequest::Create) {
                    let entry = branch
                        .filter(|entry| entry.kind == BranchKind::Local)
                        .ok_or_else(|| {
                            AppError::unknown(
                                "git.branch.selection_required",
                                "Select a local branch.",
                            )
                        })?;
                    match request {
                        EditRequest::Tracking => tracking::prepare_tracking(
                            &context,
                            &repo.workspace_id,
                            &repo.id,
                            &entry.name,
                        )
                        .map(Edit::Tracking),
                        _ => rename::prepare_rename(
                            &context,
                            &repo.workspace_id,
                            &repo.id,
                            &entry.name,
                        )
                        .map(Edit::Rename),
                    }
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
                        Edit::Tracking(plan) => if plan.current_upstream().is_some() {
                            KEEP_UPSTREAM
                        } else {
                            CLEAR_UPSTREAM
                        }
                        .to_owned(),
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
        let answer = self
            .confirmations
            .alert()
            .title(nsh_core::t!("branches.deleteDialog.title"))
            .description(nsh_core::t!(
                "branches.deleteDialog.confirmLocal",
                name = entry.name
            ))
            .cancel("cancel", nsh_core::t!("common.cancel"))
            .destructive("delete", nsh_core::t!("common.delete"))
            .show();
        crate::ui::spawn_for(self.owner, async move {
            match answer.await {
                Ok(answer) if answer.action == Some("delete") => {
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
        let label = operation.label();
        let captured = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || operation.run(&context, &repo)).await;
            self.busy.set(false);
            let state = match &result {
                Ok(Ok(Outcome::Done(_))) => Some(LogState::Succeeded),
                Ok(Ok(Outcome::Partial(_))) => Some(LogState::Partial),
                Ok(Ok(Outcome::Confirm(_) | Outcome::ConfirmMerge { .. })) => None,
                _ => Some(LogState::Failed),
            };
            if let Some(state) = state {
                self.log.record(&captured, label, state);
            }
            if !self.is_current(&captured) {
                return;
            }
            match result {
                Ok(Ok(Outcome::Done(message) | Outcome::Partial(message))) => {
                    self.notice.set(message.into());
                    on_change();
                }
                Ok(Ok(Outcome::Confirm(plan))) => self.confirm_checkout(captured, plan, on_change),
                Ok(Ok(Outcome::ConfirmMerge {
                    plan,
                    current,
                    source,
                })) => {
                    self.confirm_merge(captured, plan, current, source, on_change);
                }
                Ok(Err(error)) => {
                    self.notice.set(error.to_string().into());
                    on_change();
                }
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn confirm_merge(
        self,
        repo: RepoRef,
        plan: Box<MergePlan>,
        current: String,
        source: String,
        on_change: impl Fn() + Clone + 'static,
    ) {
        let preview = plan.preview();
        let description = if !preview.conflicts.is_empty() {
            format!(
                "Merge {source} into {current}. Resolve {} conflicting files in Changes.",
                preview.conflicts.len(),
            )
        } else if preview.fast_forward {
            format!("Fast-forward {current} to {source}, or create a merge commit.")
        } else {
            format!("Merge {source} into {current} and create a merge commit.")
        };
        let mut dialog = self
            .confirmations
            .alert()
            .title("Merge branch")
            .description(description)
            .cancel("cancel", nsh_core::t!("common.cancel"));
        if preview.fast_forward {
            dialog = dialog.action("no-ff", "Create merge commit");
        }
        let answer = dialog.action("merge", "Merge").show();
        crate::ui::spawn_for(self.owner, async move {
            let result = answer.await;
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(answer) => match answer.action {
                    Some("merge") => self.run(repo, Operation::Merge(plan, false), on_change),
                    Some("no-ff") => self.run(repo, Operation::Merge(plan, true), on_change),
                    _ => {}
                },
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
            .set(nsh_core::t!("branches.checkout.localChangesNeedAttention").into());
        let answer = self
            .confirmations
            .alert()
            .title("Switch with local changes?")
            .description(format!(
                "There are {} local changes. Choose what to do before switching to {}.",
                plan.change_count(),
                plan.local_name(),
            ))
            .cancel("cancel", nsh_core::t!("common.cancel"))
            .action("stash", "Stash and Switch")
            .destructive("discard", "Discard and Switch")
            .show();
        crate::ui::spawn_for(self.owner, async move {
            let answer = answer.await;
            if !self.is_current(&repo) {
                return;
            }
            let choice = match answer {
                Ok(answer) => match answer.action {
                    Some("stash") => checkout::CheckoutChoice::StashAndSwitch,
                    Some("discard") => checkout::CheckoutChoice::Discard,
                    _ => {
                        self.notice
                            .set(nsh_core::t!("status.sync.cancelled").into());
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
}

enum Operation {
    Checkout(BranchInfo),
    Edit {
        edit: Arc<Edit>,
        name: String,
    },
    Delete(BranchInfo),
    ConfirmCheckout(Box<checkout::CheckoutPlan>, checkout::CheckoutChoice),
    PrepareMerge {
        current: BranchInfo,
        source: BranchInfo,
    },
    Merge(Box<MergePlan>, bool),
}

enum Outcome {
    Done(String),
    Partial(String),
    Confirm(Box<checkout::CheckoutPlan>),
    ConfirmMerge {
        plan: Box<MergePlan>,
        current: String,
        source: String,
    },
}

impl Operation {
    fn label(&self) -> &'static str {
        match self {
            Self::Checkout(_) | Self::ConfirmCheckout(..) => "branches.menu.checkout",
            Self::Edit { edit, .. } => match edit.as_ref() {
                Edit::Create(_) => "branches.menu.new",
                Edit::Rename(_) => "branches.rename.title",
                Edit::Tracking(_) => "branches.tracking.confirm",
            },
            Self::Delete(_) => "branches.deleteDialog.title",
            Self::PrepareMerge { .. } | Self::Merge(..) => "branches.merge.confirm",
        }
    }

    fn progress(&self) -> &'static str {
        match self {
            Self::Checkout(_) | Self::ConfirmCheckout(..) => "Switching branch…",
            Self::Edit { edit, .. } => match edit.as_ref() {
                Edit::Create(_) => "Creating branch…",
                Edit::Rename(_) => "Renaming branch…",
                Edit::Tracking(_) => "Saving branch tracking…",
            },
            Self::Delete(_) => "Deleting branch…",
            Self::PrepareMerge { .. } => "Checking merge…",
            Self::Merge(..) => "Merging branch…",
        }
    }

    fn run(self, context: &AppContext, selected: &RepoRef) -> Result<Outcome> {
        let workspace = &selected.workspace_id;
        let repo_id = &selected.id;
        let message = match self {
            Self::Checkout(entry) => {
                use checkout::CheckoutPreparation;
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
                        return Err(crate::ui::checkout_blocked(reason));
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
                    checkout::CheckoutStash::Kept(error) => {
                        return Ok(Outcome::Partial(format!(
                            "Switched to {}. Changes are still in the stash: {error}",
                            outcome.branch.local_name
                        )));
                    }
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
                Edit::Tracking(plan) => match name.as_str() {
                    KEEP_UPSTREAM => {
                        tracking::keep_tracking(context, plan)?;
                        format!("Kept the upstream of {}", plan.local_name())
                    }
                    CLEAR_UPSTREAM => {
                        tracking::set_tracking(context, plan, None)?;
                        format!("Cleared the upstream of {}", plan.local_name())
                    }
                    upstream => {
                        tracking::set_tracking(context, plan, Some(upstream))?;
                        format!("{} now tracks {upstream}", plan.local_name())
                    }
                },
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
            Self::PrepareMerge { current, source } => {
                let plan = prepare_merge(
                    context,
                    workspace,
                    repo_id,
                    (&current.name, &current.last_commit_sha),
                    (&source.name, &source.last_commit_sha),
                )?;
                if plan.preview().up_to_date {
                    format!("{} already contains {}", current.name, source.name)
                } else {
                    return Ok(Outcome::ConfirmMerge {
                        plan: Box::new(plan),
                        current: current.name,
                        source: source.name,
                    });
                }
            }
            Self::Merge(plan, no_ff) => {
                let result = plan.execute(context, no_ff)?;
                if result.conflicts.is_empty() {
                    "Merge complete".into()
                } else {
                    return Ok(Outcome::Partial(format!(
                        "Resolve {} conflicting files in Changes",
                        result.conflicts.len()
                    )));
                }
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
    pub log: OperationLog,
}

pub(crate) fn panel(
    state: Branches,
    on_locate: impl Fn(String) + Clone + 'static,
    on_change: impl Fn() + Clone + 'static,
    sync: crate::sync::Sync,
) -> impl IntoElement {
    let rebase = crate::interactive_rebase::InteractiveRebase::new(
        state.context,
        state.repo,
        state.busy,
        state.notice,
    );
    let actions = on_change.clone();
    let checkout = on_change.clone();
    let expanded = signal(vec![SharedString::from(LOCAL)]);
    view()
        .min_h(px(0.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(crate::chrome::section_heading(|| t!("branches.title")))
                .child(
                    crate::chrome::title_action()
                        .accessibility_label(|| Some(t!("branches.menu.new").into()))
                        .disabled(move || state.busy.get() || state.repo.with(Option::is_none))
                        .child(text("+"))
                        .on_press(move || state.open_new()),
                ),
        )
        .child(
            tree()
                .app_class("-mx-2")
                .accessibility_label(|| Some(t!("branches.title").into()))
                .item_class(
                    "h-6 justify-center overflow-hidden border-l-[3px] border-transparent \
                hover:bg-popover selected:border-primary selected:bg-sidebar-selection \
                selected:hover:bg-sidebar-selection-hover focus-visible:border-ring",
                )
                .items(move || state.entries.with(|entries| branches_tree(entries)))
                .expanded(move || Some(expanded.get()))
                .on_expanded_change(move |items: &Vec<SharedString>| expanded.set(items.clone()))
                .render_item(move |entry: &TreeEntry| {
                    branch_row(state, entry, expanded, sync, rebase, actions.clone())
                })
                .selected(move || {
                    SelectValue::from(state.selected.get().or_else(|| {
                        state.entries.with(|entries| {
                            entries
                                .iter()
                                .find(|entry| entry.is_current)
                                .map(|entry| branch_id(entry).into())
                        })
                    }))
                })
                .on_selected_change(move |id: &SharedString| state.locate(id, &on_locate))
                .on_action(move |id: &SharedString| {
                    state.selected.set(Some(id.clone()));
                    state.checkout(checkout.clone());
                })
                .h(move || {
                    px(state.entries.with(|entries| {
                        let expanded = expanded.get();
                        [
                            ("group:local", BranchKind::Local),
                            ("group:remotes", BranchKind::Remote),
                        ]
                        .into_iter()
                        .map(|(id, kind)| {
                            let count = entries.iter().filter(|entry| entry.kind == kind).count();
                            usize::from(count > 0)
                                + usize::from(expanded.iter().any(|open| open.as_ref() == id))
                                    * count
                        })
                        .sum::<usize>()
                        .min(9)
                    }) as f32
                        * 24.0)
                })
                .flex_shrink(1.0),
        )
        .child(rebase.dialog(on_change))
}

fn branch_row(
    state: Branches,
    entry: &TreeEntry,
    expanded: Signal<Vec<SharedString>>,
    sync: crate::sync::Sync,
    rebase: crate::interactive_rebase::InteractiveRebase,
    on_change: impl Fn() + Clone + 'static,
) -> AnyElement {
    if entry.folder {
        let local = entry.id.as_ref() == LOCAL;
        let group = if local {
            "branches.list.localGroup"
        } else {
            "remotes.title"
        };
        let kind = if local {
            BranchKind::Local
        } else {
            BranchKind::Remote
        };
        let id = entry.id.clone();
        return view()
            .app_class(
                "h-full flex-row items-center gap-1 px-2.5 text-[10px] text-muted-foreground",
            )
            .child(dynamic(move || {
                let glyph = if expanded.with(|groups| groups.contains(&id)) {
                    crate::chrome::glyph::CHEVRON
                } else {
                    crate::chrome::glyph::CHEVRON_RIGHT
                };
                crate::chrome::icon(glyph, 11.0)
            }))
            .child(text(move || t!(group).to_uppercase()).app_class("font-semibold"))
            .child(text(move || {
                let count = state
                    .entries
                    .with(|entries| entries.iter().filter(|entry| entry.kind == kind).count());
                format!("({count})")
            }))
            .into_element();
    }
    let id = entry.id.clone();
    let local = id.starts_with("local:");
    let current = computed(move || {
        state.entries.with(|entries| {
            entries
                .iter()
                .any(|branch| branch.is_current && branch_id(branch) == id.as_ref())
        })
    });
    let row = view()
        .flex_row()
        .w_full()
        .h_full()
        .min_w(px(0.0))
        .items_center()
        .gap_1()
        .pl(px(4.0 + (entry.depth as f32) * 12.0))
        .child(crate::chrome::icon(crate::chrome::glyph::BRANCH, 11.0))
        .child(text(entry.label.clone()).min_w(px(0.0)).truncate().flex_1())
        .child(dynamic(move || {
            current
                .get()
                .then(|| text("HEAD").app_class("shrink-0 pr-3 text-[9px] text-primary"))
        }));
    let menu_action =
        |label: &'static str, unavailable: Box<dyn Fn() -> bool>, action: Box<dyn Fn()>| {
            let target = entry.id.clone();
            menu_item()
                .app_class("rounded-sm px-2 py-1 focus:bg-accent disabled:opacity-40")
                .disabled(move || state.busy.get() || unavailable())
                .child(text(move || t!(label)))
                .on_select(move || {
                    state.selected.set(Some(target.clone()));
                    action();
                })
        };
    let checkout = on_change.clone();
    let menu = context_menu()
        .w_full()
        .min_w(px(0.0))
        .trigger(row)
        .popup_class(
            "rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md",
        )
        .child(menu_action(
            "branches.menu.checkout",
            Box::new(move || current.get()),
            Box::new(move || state.checkout(checkout.clone())),
        ));
    if !local {
        return menu
            .child(menu_action(
                "branches.deleteRemote.menuItem",
                Box::new(|| false),
                Box::new(move || {
                    if let Some(branch) = state.selected_branch() {
                        sync.delete_remote(branch, on_change.clone());
                    }
                }),
            ))
            .into_element();
    }
    let delete = on_change.clone();
    menu.child(menu_action(
        "branches.menu.pushGeneric",
        Box::new(|| false),
        Box::new(move || {
            if let Some(branch) = state.selected_branch() {
                sync.push_branch(branch);
            }
        }),
    ))
    .child(menu_separator().app_class("my-1 h-px bg-border"))
    .child(menu_action(
        "common.rename",
        Box::new(|| false),
        Box::new(move || state.begin_edit(EditRequest::Rename)),
    ))
    .child(menu_action(
        "branches.menu.tracking",
        Box::new(|| false),
        Box::new(move || state.begin_edit(EditRequest::Tracking)),
    ))
    .child(menu_action(
        "branches.menu.mergeIntoCurrent",
        Box::new(move || current.get()),
        Box::new(move || state.merge(on_change.clone())),
    ))
    .child(menu_action(
        "branches.menu.interactiveRebase",
        Box::new(move || current.get()),
        Box::new(move || {
            if let Some(branch) = state.selected_branch() {
                rebase.open(branch.name);
            }
        }),
    ))
    .child(menu_separator().app_class("my-1 h-px bg-border"))
    .child(menu_action(
        "common.delete",
        Box::new(move || current.get()),
        Box::new(move || state.delete(delete.clone())),
    ))
    .into_element()
}

fn edit_dialog(state: Branches, on_change: impl Fn() + Clone + 'static) -> AnyElement {
    let title = match state.edit.get_untracked().as_deref() {
        Some(Edit::Tracking(plan)) => {
            return tracking_dialog(state, plan, on_change).into_element();
        }
        Some(Edit::Rename(_)) => "branches.rename.title",
        _ => "branches.menu.new",
    };
    let submit = on_change.clone();
    crate::ui::dialog()
        .label(move || t!(title))
        .on_cancel(move || state.close_edit())
        .child(crate::ui::dialog_body(
            view()
                .gap_3()
                .p_4()
                .child(crate::ui::dialog_heading(
                    move || t!(title),
                    move || state.close_edit(),
                ))
                .child(
                    crate::ui::dialog_input()
                        .label(|| t!("branches.newBranch.name"))
                        .placeholder(|| t!("branches.newBranch.name"))
                        .value(state.name)
                        .on_change(move |name: &str| state.name.set(name.to_owned()))
                        .on_submit(move |_: &str| state.apply_edit(submit.clone())),
                )
                .child(
                    crate::ui::dialog_actions()
                        .child(
                            crate::ui::dialog_secondary()
                                .child(text(|| nsh_core::t!("common.cancel")))
                                .on_press(move || state.close_edit()),
                        )
                        .child(
                            crate::ui::dialog_primary()
                                .child(text(|| nsh_core::t!("common.save")))
                                .disabled(move || {
                                    state.busy.get()
                                        || state.name.with(|name| name.trim().is_empty())
                                })
                                .on_press(move || state.apply_edit(on_change.clone())),
                        ),
                ),
            440.0,
        ))
        .into_element()
}

fn tracking_dialog(
    state: Branches,
    plan: &tracking::TrackingPlan,
    on_change: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let name: SharedString = plan.local_name().to_owned().into();
    let current = plan.current_upstream().map(ToOwned::to_owned);
    let current_is_remote = plan.current_is_remote();
    let mut remotes = plan
        .remote_branches()
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    remotes.sort();
    let label = move || t!("branches.tracking.title", name = name);
    let selected = current.clone();
    crate::ui::dialog()
        .label(label.clone())
        .on_cancel(move || state.close_edit())
        .child(crate::ui::dialog_body(
            view()
                .p_4()
                .gap_3()
                .child(crate::ui::dialog_heading(label, move || state.close_edit()))
                .child(text(move || {
                    let upstream = current
                        .clone()
                        .unwrap_or_else(|| t!("branches.tracking.none"));
                    t!("branches.tracking.description", upstream = upstream)
                }))
                .child(
                    crate::ui::dialog_select(|| t!("branches.tracking.aria"), {
                        let selected = selected.clone();
                        move || {
                            Some(match state.name.get().as_str() {
                                KEEP_UPSTREAM => selected.clone().unwrap_or_default().into(),
                                CLEAR_UPSTREAM => t!("branches.tracking.none").into(),
                                name => name.to_owned().into(),
                            })
                        }
                    })
                    .items(move || {
                        selected
                            .iter()
                            .map(|name| {
                                SelectItem::new(
                                    KEEP_UPSTREAM,
                                    t!("branches.tracking.keep", name = name),
                                )
                            })
                            .chain(std::iter::once(SelectItem::new(
                                CLEAR_UPSTREAM,
                                t!("branches.tracking.none"),
                            )))
                            .chain(
                                remotes
                                    .iter()
                                    .filter(|name| {
                                        !current_is_remote || selected.as_ref() != Some(name)
                                    })
                                    .map(|name| SelectItem::new(name.clone(), name.clone())),
                            )
                            .collect::<Vec<_>>()
                    })
                    .value(move || SelectValue::from(Some(SharedString::from(state.name.get()))))
                    .on_change(move |value: &Option<SharedString>| {
                        if let Some(value) = value {
                            state.name.set(value.to_string());
                        }
                    }),
                )
                .child(
                    crate::ui::dialog_actions()
                        .child(
                            crate::ui::dialog_secondary()
                                .child(text(|| t!("common.cancel")))
                                .on_press(move || state.close_edit()),
                        )
                        .child(
                            crate::ui::dialog_primary()
                                .child(text(|| t!("branches.tracking.confirm")))
                                .disabled(state.busy)
                                .on_press(move || state.apply_edit(on_change.clone())),
                        ),
                ),
            470.0,
        ))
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
        let item = TreeItem::new(branch_id(branch), branch.name.clone());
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
