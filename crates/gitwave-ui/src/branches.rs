use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

use checkout::merge::{MergePlan, prepare_merge};
use checkout::rebase::{RebasePlan, prepare_rebase};
use gitwave_core::application::desktop_services::{
    RebaseKind, history_time_label, references::head_commit,
};
use gitwave_core::application::{
    AppContext, branch_checkout as checkout, branch_create as create, branch_delete as delete,
    branch_rename as rename, branch_tracking as tracking,
};
use gitwave_core::domain::{
    branch::{BranchInfo, BranchKind},
    error::{AppError, Result},
    workspace::RepoRef,
};
use nsh_base::{
    SelectItem, SelectValue, Tree, TreeApi, TreeEntry, TreeItem, button, menu_item, menu_separator,
    popover, tree,
};
use nsh_core::{
    element::{KeyOptions, input, on_key_with},
    keymap::When,
    prelude::*,
    t,
};

const LOCAL: &str = "group:local";
const KEEP_UPSTREAM: &str = "keep";
const CLEAR_UPSTREAM: &str = "clear";

#[derive(Clone, PartialEq, Eq)]
struct PickerBranch {
    name: String,
    id: SharedString,
    is_current: bool,
}

#[derive(Clone, Copy)]
enum PickerMove {
    Up,
    Down,
    Home,
    End,
}

fn picker_index(
    branches: &[PickerBranch],
    highlighted: Option<&str>,
    movement: PickerMove,
) -> Option<usize> {
    let current = highlighted.and_then(|id| {
        branches
            .iter()
            .position(|branch| branch.id.as_ref() == id && !branch.is_current)
    });
    let selectable = |branch: &PickerBranch| !branch.is_current;
    match movement {
        PickerMove::Home => branches.iter().position(selectable),
        PickerMove::End => branches.iter().rposition(selectable),
        PickerMove::Up => branches[..current.unwrap_or(branches.len())]
            .iter()
            .rposition(selectable)
            .or(current),
        PickerMove::Down => {
            let start = current.map_or(0, |index| index + 1);
            branches[start..]
                .iter()
                .position(selectable)
                .map(|index| start + index)
                .or(current)
        }
    }
}

fn picker_target<'a>(
    branches: &'a [PickerBranch],
    highlighted: Option<&str>,
    query: &str,
) -> Option<&'a PickerBranch> {
    if let Some(id) = highlighted {
        return branches
            .iter()
            .find(|branch| branch.id.as_ref() == id && !branch.is_current);
    }
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    branches
        .iter()
        .find(|branch| branch.name == query)
        .or(match branches {
            [only] => Some(only),
            _ => None,
        })
        .filter(|branch| !branch.is_current)
}

#[derive(Clone, Copy)]
enum EditRequest {
    Create,
    Rename,
    Tracking,
}

enum Edit {
    Create {
        plan: create::CreatePlan,
        base: String,
    },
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
        self.begin_edit(EditRequest::Create, self.selected_commit.get_untracked());
    }

    pub(crate) fn open_from(self, tip: String) {
        self.begin_edit(EditRequest::Create, Some(tip));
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

    pub(crate) fn picker(self, refresh: impl Fn() + Clone + 'static) -> impl IntoElement {
        let open = signal(false);
        let filter = signal(String::new());
        let highlighted = signal(None::<SharedString>);
        let search_focused = signal(false);
        let list = element_ref();
        let visible_rows = stored(None);
        let opened_for = stored(None::<RepoRef>);
        let reset = move || {
            filter.set(String::new());
            highlighted.set(None);
            opened_for.replace(None);
        };
        let close = move || {
            open.set(false);
            reset();
        };
        effect(move || {
            self.repo.with(|_| ());
            close();
        });
        let current = move || {
            self.entries.with(|entries| {
                entries
                    .iter()
                    .find(|branch| branch.is_current)
                    .map(|branch| branch.name.clone())
                    .unwrap_or_else(|| t!("branches.title"))
            })
        };
        let filtered = computed(move || {
            if !open.get() {
                return Vec::new();
            }
            let query = filter.with(|q| q.trim().to_lowercase());
            self.entries.with(|entries| {
                entries
                    .iter()
                    .filter(|branch| {
                        branch.kind == BranchKind::Local
                            && (query.is_empty() || branch.name.to_lowercase().contains(&query))
                    })
                    .map(|branch| PickerBranch {
                        name: branch.name.clone(),
                        id: branch_id(branch).into(),
                        is_current: branch.is_current,
                    })
                    .collect::<Vec<_>>()
            })
        });
        let is_empty = computed(move || filtered.with(Vec::is_empty));
        let choose = move |id: SharedString| {
            let repo = self.repo.get_untracked();
            if self.busy.get_untracked()
                || !open.get_untracked()
                || repo.is_none()
                || opened_for.get() != repo
            {
                return;
            }
            close();
            self.selected.set(Some(id));
            self.checkout(refresh.clone());
        };
        let submit = choose.clone();
        effect(move || {
            if !open.get() || !search_focused.get() {
                return;
            }
            for (key, movement) in [
                ("up", PickerMove::Up),
                ("down", PickerMove::Down),
                ("home", PickerMove::Home),
                ("end", PickerMove::End),
            ] {
                on_key_with(
                    key,
                    KeyOptions {
                        when: When::Always,
                        for_focus: true,
                        repeat: true,
                        ..KeyOptions::default()
                    },
                    move |_| {
                        if self.busy.get_untracked() {
                            return;
                        }
                        let active = highlighted.get_untracked();
                        let next = filtered.with_untracked(|branches| {
                            let index = picker_index(branches, active.as_deref(), movement)?;
                            Some((index, branches[index].id.clone()))
                        });
                        if let Some((index, id)) = next {
                            highlighted.set(Some(id));
                            let visible = visible_rows.get();
                            if !visible.is_some_and(|(first, last)| (first..=last).contains(&index))
                            {
                                let position = if visible.is_some_and(|(first, _)| index < first) {
                                    0.0
                                } else {
                                    1.0
                                };
                                list.scroll_to_index(
                                    index as u32,
                                    Percentage(position),
                                    px(0.0),
                                    false,
                                );
                            }
                        }
                    },
                );
            }
        });
        popover()
            .open(move || Some(open.get()))
            .on_open_change(move |event: &nsh_base::PopoverEvent| {
                if let nsh_base::PopoverEvent::OpenChange(next, _) = *event {
                    open.set(next);
                    if next {
                        opened_for.replace(self.repo.get_untracked());
                    } else {
                        reset();
                    }
                }
            })
            .popup_class(crate::ui::theme_class(
                "w-[260px] rounded-(--radius) border border-border bg-popover p-1.5 text-popover-foreground shadow-md",
                "w-[260px] rounded-(--radius) border border-border bg-popover p-1.5 text-popover-foreground shadow-lg",
            ))
            .trigger(
                button()
                    .disabled(move || self.busy.get() || !self.entries.with(|entries| {
                        entries.iter().any(|branch| branch.kind == BranchKind::Local)
                    }))
                    .app_class(crate::ui::glass_class(
                        "cursor-pointer disabled:cursor-default h-8 min-w-[112px] max-w-[220px] flex-row items-center gap-2 rounded-md border border-workbench-divider bg-workbench-panel px-2.5 text-[13px] hover:bg-accent focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px]",
                        "cursor-pointer disabled:cursor-default h-8 min-w-[112px] max-w-[220px] flex-row items-center gap-2 rounded-md border border-workbench-glass-border bg-workbench-glass-control px-2.5 text-[13px] hover:bg-workbench-glass-control-hover focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px]",
                    ))
                    .child(crate::chrome::icon(crate::chrome::glyph::BRANCH, 15.0))
                    .child(text(current).flex_1().min_w(px(0.0)).truncate())
                    .child(crate::chrome::icon(crate::chrome::glyph::CHEVRON, 12.0)),
            )
            .child(
                view()
                    .gap_1()
                    .child(
                        input()
                            .app_class("h-7 rounded-sm border border-input bg-background px-2 text-xs")
                            .auto_focus(true)
                            .submit_behavior(SubmitBehavior::Submit)
                            .label(|| t!("common.search"))
                            .placeholder(|| t!("common.search"))
                            .value(filter)
                            .on_focus(move || search_focused.set(true))
                            .on_blur(move || search_focused.set(false))
                            .on_change(move |value: &str| {
                                highlighted.set(None);
                                filter.set(value.to_owned());
                                list.scroll_to_offset(px(0.0), false);
                            })
                            .on_key_press(move |key: &str| {
                                if key == "Escape" {
                                    close();
                                }
                            })
                            .on_submit(move |query: &str| {
                                // The field may submit a new value before the results catch up.
                                if filter.with_untracked(|filtered_query| filtered_query != query) {
                                    return;
                                }
                                let active = highlighted.get_untracked();
                                let target = filtered.with_untracked(|items| {
                                    picker_target(items, active.as_deref(), query)
                                        .map(|branch| branch.id.clone())
                                });
                                if let Some(target) = target {
                                    submit(target);
                                }
                            }),
                    )
                    .child(dynamic(move || {
                        let choose = choose.clone();
                        if is_empty.get() {
                            text(|| t!("branches.list.empty"))
                                .app_class("px-2 py-2 text-xs text-muted-foreground")
                                .into_element()
                        } else {
                            virtual_list(
                                move || filtered.with(Vec::len),
                                move |row| {
                                    let entry = computed(move || {
                                        filtered.with(|items| items.get(row.index()).cloned())
                                    });
                                    let choose = choose.clone();
                                    button()
                                        .w_full()
                                        .h(px(28.0))
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .app_class(
                                            "cursor-pointer disabled:cursor-default rounded-sm px-2 text-xs hover:bg-accent focus-visible:bg-accent disabled:text-muted-foreground \
                                             selected:bg-workbench-selection selected:hover:bg-workbench-selection selected:outline-2 \
                                             selected:outline-workbench-outline selected:outline-offset-[-2px]",
                                        )
                                        .selected(move || {
                                            highlighted.with(|active| {
                                                active.as_ref().is_some_and(|active| {
                                                    entry.with(|item| {
                                                        item.as_ref().is_some_and(|branch| {
                                                            !branch.is_current && branch.id == *active
                                                        })
                                                    })
                                                })
                                            })
                                        })
                                        .disabled(move || {
                                            self.busy.get()
                                                || entry.with(|item| {
                                                    item.as_ref().is_none_or(|branch| branch.is_current)
                                                })
                                        })
                                        .child(
                                            text(move || {
                                                if entry.with(|item| {
                                                    item.as_ref().is_some_and(|branch| branch.is_current)
                                                }) {
                                                    "✓"
                                                } else {
                                                    ""
                                                }
                                            })
                                            .w(px(12.0))
                                            .flex_none(),
                                        )
                                        .child(
                                            text(move || {
                                                entry.with(|item| {
                                                    item.as_ref()
                                                        .map(|branch| branch.name.clone())
                                                        .unwrap_or_default()
                                                })
                                            })
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .truncate(),
                                        )
                                        .on_press(move || {
                                            let target = entry.with_untracked(|item| {
                                                item.as_ref()
                                                    .filter(|branch| !branch.is_current)
                                                    .map(|branch| branch.id.clone())
                                            });
                                            if let Some(target) = target {
                                                choose(target);
                                            }
                                        })
                                        .into_element()
                                },
                            )
                            .element_ref(&list)
                            .viewability(Viewability {
                                item_visible_threshold: Some(Percentage(0.995)),
                                ..Viewability::default()
                            })
                            .on_viewable_items_change(move |items: &ViewableItems| {
                                visible_rows.replace(items.viewable);
                            })
                            .estimated_item_size(px(28.0))
                            .h(move || {
                                let count = filtered.with(Vec::len);
                                px((count.min(10) as f32) * 28.0)
                            })
                            .into_element()
                        }
                    })),
            )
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

    fn rebase(self, on_change: impl Fn() + Clone + 'static) {
        let Some(source) = self.selected_branch().filter(|branch| {
            branch.kind == BranchKind::Local
                && !branch.is_current
                && !branch.last_commit_sha.is_empty()
        }) else {
            return;
        };
        let current = self.entries.with_untracked(|entries| {
            entries
                .iter()
                .find(|branch| branch.is_current && branch.kind == BranchKind::Local)
                .cloned()
        });
        let Some((current, repo)) = current.zip(self.repo.get_untracked()) else {
            return;
        };
        self.run(
            repo,
            Operation::PrepareRebase { current, source },
            on_change,
        );
    }

    fn locate(self, id: &SharedString, on_locate: impl Fn(String)) {
        self.selected.set(Some(id.clone()));
        if let Some(branch) = self
            .selected_branch()
            .filter(|branch| !branch.last_commit_sha.is_empty())
        {
            on_locate(branch.last_commit_sha);
        }
    }

    fn begin_edit(self, request: EditRequest, from: Option<String>) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let branch = self.selected_branch();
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
                    let (from, base) = match from {
                        Some(sha) => {
                            let base = branch
                                .filter(|branch| branch.last_commit_sha == sha)
                                .map(|branch| branch.name)
                                .unwrap_or_else(|| sha.chars().take(7).collect());
                            (sha, base)
                        }
                        None => {
                            let (sha, branch) = head_commit(&repo)?;
                            let base = branch.unwrap_or_else(|| sha.chars().take(7).collect());
                            (sha, base)
                        }
                    };
                    let plan =
                        create::prepare_create(&context, &repo.workspace_id, &repo.id, &from)?;
                    Ok(Edit::Create { plan, base })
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
                        Edit::Create { .. } => String::new(),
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
            .description(nsh_core::t!("branches.deleteDialog.description"))
            .detail(
                nsh_core::t!("branches.deleteDialog.branchLabel"),
                entry.name.clone(),
            )
            .split_actions(0.3125)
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
        self.notice.set(match operation {
            Operation::PrepareRebase { .. } | Operation::Rebase(..) => {
                t!("branches.rebase.running").into()
            }
            _ => operation.progress().into(),
        });
        let captured = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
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
                Ok(Ok(Outcome::ConfirmMerge {
                    plan,
                    current,
                    source,
                })) => {
                    self.confirm_merge(captured, plan, current, source, on_change);
                }
                Ok(Ok(Outcome::ConfirmRebase {
                    plan,
                    current,
                    source,
                })) => {
                    let answer = self
                        .confirmations
                        .alert()
                        .title(t!("branches.menu.rebaseCurrentOntoThis"))
                        .description(t!(
                            "branches.rebase.confirmDescription",
                            current = current,
                            name = source
                        ))
                        .cancel("cancel", t!("common.cancel"))
                        .action("rebase", t!("branches.rebase.confirm"))
                        .show();
                    let answer = answer.await;
                    if !self.is_current(&captured) {
                        return;
                    }
                    match answer {
                        Ok(answer) if answer.action == Some("rebase") => {
                            self.run(captured, Operation::Rebase(plan, source), on_change);
                        }
                        Ok(_) => self.notice.set(t!("status.sync.cancelled").into()),
                        Err(error) => self.notice.set(error.to_string().into()),
                    }
                }
                Ok(Ok(Outcome::Rebased {
                    source,
                    conflicts,
                    kind,
                })) => {
                    let message = match kind {
                        RebaseKind::AlreadyUpToDate => {
                            t!("branches.irebase.upToDate", name = source)
                        }
                        RebaseKind::Conflicts if conflicts.is_empty() => {
                            t!("branches.rebase.hitConflictsPlain", name = source)
                        }
                        RebaseKind::Conflicts => t!(
                            "branches.rebase.hitConflicts",
                            name = source,
                            files = conflicts.join(", ")
                        ),
                        _ => t!("branches.rebase.completed", name = source),
                    };
                    self.notice.set(message.into());
                    on_change();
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
    PrepareRebase {
        current: BranchInfo,
        source: BranchInfo,
    },
    Rebase(Box<RebasePlan>, String),
}

enum Outcome {
    Done(String),
    Confirm(Box<checkout::CheckoutPlan>),
    ConfirmMerge {
        plan: Box<MergePlan>,
        current: String,
        source: String,
    },
    ConfirmRebase {
        plan: Box<RebasePlan>,
        current: String,
        source: String,
    },
    Rebased {
        source: String,
        conflicts: Vec<String>,
        kind: RebaseKind,
    },
}

impl Operation {
    fn progress(&self) -> &'static str {
        match self {
            Self::Checkout(_) | Self::ConfirmCheckout(..) => "Switching branch…",
            Self::Edit { edit, .. } => match edit.as_ref() {
                Edit::Create { .. } => "Creating branch…",
                Edit::Rename(_) => "Renaming branch…",
                Edit::Tracking(_) => "Saving branch tracking…",
            },
            Self::Delete(_) => "Deleting branch…",
            Self::PrepareMerge { .. } => "Checking merge…",
            Self::Merge(..) => "Merging branch…",
            Self::PrepareRebase { .. } | Self::Rebase(..) => "Rebasing…",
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
                    checkout::CheckoutStash::Kept(error) => format!(
                        "Switched to {}. Changes are still in the stash: {error}",
                        outcome.branch.local_name
                    ),
                    _ => format!("Switched to {}", outcome.branch.local_name),
                }
            }
            Self::Edit { edit, name } => match edit.as_ref() {
                Edit::Create { plan, .. } => {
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
                    format!(
                        "Resolve {} conflicting files in Changes",
                        result.conflicts.len()
                    )
                }
            }
            Self::PrepareRebase { current, source } => {
                let plan = prepare_rebase(
                    context,
                    workspace,
                    repo_id,
                    (&current.name, &current.last_commit_sha),
                    (&source.name, &source.last_commit_sha),
                )?;
                return Ok(Outcome::ConfirmRebase {
                    plan: Box::new(plan),
                    current: current.name,
                    source: source.name,
                });
            }
            Self::Rebase(plan, source) => {
                let result = plan.execute(context)?;
                return Ok(Outcome::Rebased {
                    source,
                    conflicts: result.conflicts,
                    kind: result.kind,
                });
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
    state: Branches,
    on_locate: impl Fn(String) + Clone + 'static,
    on_change: impl Fn() + Clone + 'static,
    sync: crate::sync::Sync,
    tags: crate::tags::Tags,
    change_count: Memo<Option<usize>>,
) -> impl IntoElement {
    let rebase = crate::interactive_rebase::InteractiveRebase::new(
        state.context,
        state.repo,
        state.busy,
        state.notice,
        change_count,
    );
    let open = signal(true);
    let menu_target = signal(None::<SharedString>);
    let expanded_groups = signal(None::<Vec<SharedString>>);
    effect(move || {
        state.repo.get();
        menu_target.set(None);
        expanded_groups.set(None);
    });
    let expanded = computed(move || {
        expanded_groups.get().unwrap_or_else(|| {
            let mut groups = vec![SharedString::from(LOCAL)];
            state.entries.with(|entries| {
                if let Some((prefix, _)) = entries
                    .iter()
                    .find(|branch| branch.is_current)
                    .and_then(|branch| branch.name.split_once('/'))
                {
                    groups.push(branch_folder_id(LOCAL, prefix).into());
                }
            });
            groups
        })
    });
    let items = computed(move || {
        state
            .entries
            .with(|entries| branches_tree(entries, &t!("branches.list.localGroup")))
    });
    let current_branch = computed(move || {
        state.entries.with(|entries| {
            entries
                .iter()
                .find(|branch| branch.is_current)
                .map(|branch| SharedString::from(branch_id(branch)))
        })
    });
    let selected = computed(move || {
        items.with(|items| selected_branch_row(items, state.selected.get(), current_branch.get()))
    });
    let tree_ref = component_ref::<Tree>();
    let previous_head = stored(None::<(RepoRef, SharedString)>);
    effect(move || {
        let head = state.repo.get().zip(current_branch.get());
        let previous = previous_head.replace(head.clone());
        if let Some((repo, branch)) = head
            && previous
                .is_some_and(|(old_repo, old_branch)| old_repo == repo && old_branch != branch)
        {
            state.selected.set(Some(branch.clone()));
            if let Some(api) = tree_ref.api::<TreeApi>() {
                api.reveal_item(branch.to_string());
            }
        }
    });
    let row_locate = on_locate.clone();
    let row_change = on_change.clone();
    let rows = tree()
        .component_ref(&tree_ref)
        .accessibility_label(|| Some(t!("branches.title").into()))
        .item_class(crate::ui::theme_class(
            "group/branch-row cursor-pointer disabled:cursor-default h-8 selected:h-10 justify-center overflow-hidden rounded-md border border-transparent \
             hover:bg-sidebar-accent selected:border-workbench-outline selected:bg-workbench-selection \
             selected:hover:bg-workbench-selection focus-visible:outline-2 focus-visible:outline-workbench-outline \
             focus-visible:outline-offset-[-2px]",
            "group/branch-row cursor-pointer disabled:cursor-default h-8 selected:h-10 justify-center overflow-hidden rounded-[4px] border border-transparent \
             hover:bg-sidebar-accent selected:border-workbench-outline selected:bg-workbench-selection \
             selected:hover:bg-workbench-selection focus-visible:outline-2 focus-visible:outline-workbench-outline \
             focus-visible:outline-offset-[-2px]",
        ))
        .items(move || items.get())
        .expanded(move || Some(expanded.get()))
        .on_expanded_change(move |groups: &Vec<SharedString>| {
            expanded_groups.set(Some(groups.clone()))
        })
        .render_item(move |entry: &TreeEntry| {
            branch_row(
                BranchRow {
                    state,
                    expanded,
                    selected,
                    menu_target,
                    tree_ref,
                    sync,
                    tags,
                    rebase,
                    on_locate: row_locate.clone(),
                    on_change: row_change.clone(),
                },
                entry,
            )
        })
        .selected(move || SelectValue::from(selected.get()))
        .on_selected_change(move |id: &SharedString| state.selected.set(Some(id.clone())))
        .on_action(move |id: &SharedString| state.locate(id, &on_locate))
        .h(move || {
            let rows = items.with(|items| visible_branch_rows(items, &expanded.get()));
            px(rows.min(9) as f32 * 32.0
                + if rows > 0 && selected.with(Option::is_some) {
                    8.0
                } else {
                    0.0
                })
        })
        .flex_shrink(1.0);
    view()
        .min_h(px(0.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    crate::chrome::resource_disclosure(open, crate::chrome::glyph::BRANCH, || {
                        t!("branches.title")
                    })
                    .flex_1()
                    .on_press(move || open.update(|open| *open = !*open)),
                )
                .child(
                    crate::chrome::resource_add(|| t!("branches.menu.new"))
                        .disabled(move || state.busy.get() || state.repo.with(Option::is_none))
                        .on_press(move || state.open_new()),
                ),
        )
        .child(
            view()
                .app_class(move || (!open.get()).then(|| SharedString::from("hidden")))
                .on_context_menu(move |event: &ContextMenuEvent| {
                    if event.pointer_type.is_none() {
                        menu_target.set(selected.get_untracked());
                    }
                })
                .child(rows)
                .child(dynamic(move || {
                    (state.repo.with(Option::is_some) && items.with(Vec::is_empty)).then(|| {
                        text(|| t!("branches.list.empty"))
                            .app_class("px-2 py-1 text-[11px] text-workbench-muted")
                    })
                })),
        )
        .child(rebase.dialog(on_change))
}

struct BranchRow<L, C> {
    state: Branches,
    expanded: Memo<Vec<SharedString>>,
    selected: Memo<Option<SharedString>>,
    menu_target: Signal<Option<SharedString>>,
    tree_ref: ComponentRef<Tree>,
    sync: crate::sync::Sync,
    tags: crate::tags::Tags,
    rebase: crate::interactive_rebase::InteractiveRebase,
    on_locate: L,
    on_change: C,
}

fn branch_row(
    row: BranchRow<impl Fn(String) + Clone + 'static, impl Fn() + Clone + 'static>,
    entry: &TreeEntry,
) -> AnyElement {
    let BranchRow {
        state,
        expanded,
        selected,
        menu_target,
        tree_ref,
        sync,
        tags,
        rebase,
        on_locate,
        on_change,
    } = row;
    let indent = 4.0 + entry.depth as f32 * 12.0;
    let id = entry.id.clone();
    if entry.folder {
        return view()
            .app_class("h-full flex-row items-center gap-1 text-[10px] text-workbench-muted")
            .pl(px(indent))
            .child(crate::chrome::disclosure_icon(
                move || expanded.with(|groups| groups.contains(&id)),
                11.0,
            ))
            .child(text(entry.label.clone()).app_class("font-semibold"))
            .into_element();
    }

    let branch = computed(move || {
        state.entries.with(|entries| {
            entries
                .iter()
                .find(|branch| branch_id(branch) == id.as_ref())
                .cloned()
        })
    });
    let current = move || branch.with(|item| item.as_ref().is_some_and(|branch| branch.is_current));
    let missing_tip = move || {
        branch.with(|item| {
            item.as_ref()
                .is_none_or(|branch| branch.last_commit_sha.is_empty())
        })
    };
    let target = entry.id.clone();
    let selected_id = entry.id.clone();
    let checkout = on_change.clone();
    let trigger =
        view()
            .flex_row()
            .w_full()
            .h_full()
            .min_w(px(0.0))
            .items_center()
            .gap_1()
            .pl(px(indent))
            .pr_2()
            .tooltip(crate::chrome::tooltip_label(move || {
                branch.with(|item| match item {
                    Some(branch) if branch.upstream.is_some() => format!(
                        "{} → {}",
                        branch.name,
                        branch.upstream.as_deref().unwrap_or_default()
                    ),
                    Some(branch) if !branch.last_commit_sha.is_empty() => {
                        format!("{} · {}", branch.name, branch.last_commit_sha)
                    }
                    Some(branch) => branch.name.clone(),
                    None => String::new(),
                })
            }))
            // Own pointer presses so Tree::Action remains the keyboard default.
            .on_press(move |event: &PressEvent| {
                state.locate(&target, &on_locate);
                if let Some(api) = tree_ref.api::<TreeApi>() {
                    api.focus();
                }
                if event.clicks == 2 {
                    state.checkout(checkout.clone());
                }
            })
            .child(crate::chrome::icon(crate::chrome::glyph::BRANCH, 11.0))
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(text(entry.label.clone()).truncate())
                    .child(dynamic(move || {
                        if !selected.with(|selected| selected.as_ref() == Some(&selected_id)) {
                            return None;
                        }
                        branch.with(|item| {
                            let branch = item.as_ref()?;
                            let label = if let Some(upstream) = &branch.upstream {
                                format!("→ {upstream}")
                            } else {
                                let sha = branch.last_commit_sha.get(..7)?;
                                if branch.last_commit_time > 0 {
                                    let date = history_time_label(
                                        branch.last_commit_time,
                                        chrono::Local::now().timestamp(),
                                        nsh_core::element::locale().language() == "zh",
                                    );
                                    format!("{sha} · {date}")
                                } else {
                                    sha.to_owned()
                                }
                            };
                            Some(
                                text(label)
                                    .truncate()
                                    .app_class("text-[10px] text-foreground"),
                            )
                        })
                    })),
            )
            .child(dynamic(move || {
                branch.with(|item| {
                    let branch = item.as_ref()?;
                    Some(
                        view()
                            .max_w(px(110.0))
                            .min_w(px(0.0))
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .app_class("text-[10px] text-workbench-muted group-selected/branch-row:text-foreground")
                            .children([
                                (branch.ahead, crate::chrome::glyph::ARROW_UP, "branches.status.ahead"),
                                (branch.behind, crate::chrome::glyph::ARROW_DOWN, "branches.status.behind"),
                            ].into_iter().filter(|(count, _, _)| *count > 0).map(|(count, glyph, label)| {
                                view()
                                    .flex_none()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(1.0))
                                    .role(AccessibilityRole::Group)
                                    .label(move || t!(label, count = count))
                                    .child(crate::chrome::icon(glyph, 10.0))
                                    .child(text(count.to_string()))
                            }))
                            .children(branch.is_current.then(|| {
                                text("HEAD").app_class("shrink-0 rounded border border-workbench-outline bg-workbench-selection px-1 text-[9px] font-semibold text-workbench-ink")
                            })),
                    )
                })
            }));
    let menu_action = |label: &'static str,
                       writes: bool,
                       unavailable: Box<dyn Fn() -> bool>,
                       action: Box<dyn Fn()>| {
        let target = entry.id.clone();
        menu_item()
            .app_class("cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 focus:bg-accent disabled:opacity-40")
            .disabled(move || (writes && state.busy.get()) || unavailable())
            .child(text(move || t!(label)))
            .on_select(move || {
                if writes {
                    state.selected.set(Some(target.clone()));
                }
                action();
            })
    };
    let open_id = entry.id.clone();
    let closed_id = entry.id.clone();
    let change = on_change.clone();
    let menu = crate::chrome::row_context_menu()
        .w_full()
        .min_w(px(0.0))
        .open(move || Some(menu_target.with(|target| target.as_ref() == Some(&open_id))))
        .on_open_change(move |event: &nsh_base::ContextMenuEvents| {
            let nsh_base::ContextMenuEvents::OpenChange(open, reason) = event else {
                return;
            };
            if *open {
                menu_target.set(Some(closed_id.clone()));
            } else if menu_target.with_untracked(|target| target.as_ref() == Some(&closed_id)) {
                menu_target.set(None);
                if matches!(reason, nsh_base::OpenChangeReason::Cancel)
                    && let Some(api) = tree_ref.api::<TreeApi>()
                {
                    api.focus();
                }
            }
        })
        .trigger(trigger)
        .child(menu_action(
            "branches.menu.checkout",
            true,
            Box::new(move || current() || missing_tip()),
            Box::new(move || state.checkout(change.clone())),
        ));
    let copy_name = menu_action(
        "branches.menu.copyName",
        false,
        Box::new(|| false),
        Box::new(move || {
            if let Some(branch) = branch.get_untracked() {
                drop(nsh_core::element::set_clipboard(branch.name));
            }
        }),
    );
    if !entry.id.starts_with("local:") {
        return menu
            .child(copy_name)
            .child(menu_action(
                "branches.deleteRemote.menuItem",
                true,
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
    let merge = on_change.clone();
    menu.child(menu_action(
        "branches.menu.pushGeneric",
        true,
        Box::new(missing_tip),
        Box::new(move || {
            if let Some(branch) = state.selected_branch() {
                sync.push_branch(branch);
            }
        }),
    ))
    .child(menu_action(
        "branches.menu.new",
        true,
        Box::new(missing_tip),
        Box::new(move || {
            if let Some(branch) = state.selected_branch() {
                state.begin_edit(EditRequest::Create, Some(branch.last_commit_sha));
            }
        }),
    ))
    .child(menu_action(
        "branches.menu.newTag",
        true,
        Box::new(missing_tip),
        Box::new(move || {
            if let Some(branch) = state.selected_branch() {
                tags.open_at(branch.last_commit_sha);
            }
        }),
    ))
    .child(menu_separator().app_class("my-1 h-px bg-border"))
    .child(menu_action(
        "branches.menu.tracking",
        true,
        Box::new(|| false),
        Box::new(move || state.begin_edit(EditRequest::Tracking, None)),
    ))
    .child(menu_action(
        "common.rename",
        true,
        Box::new(|| false),
        Box::new(move || state.begin_edit(EditRequest::Rename, None)),
    ))
    .child(menu_action(
        "common.delete",
        true,
        Box::new(current),
        Box::new(move || state.delete(delete.clone())),
    ))
    .child(copy_name)
    .child(menu_separator().app_class("my-1 h-px bg-border"))
    .child(menu_action(
        "branches.menu.mergeIntoCurrent",
        true,
        Box::new(move || current() || missing_tip()),
        Box::new(move || state.merge(merge.clone())),
    ))
    .child(menu_action(
        "branches.menu.rebaseCurrentOntoThis",
        true,
        Box::new(move || current() || missing_tip()),
        Box::new(move || state.rebase(on_change.clone())),
    ))
    .child(menu_action(
        "branches.menu.interactiveRebase",
        true,
        Box::new(current),
        Box::new(move || {
            if let Some(branch) = state.selected_branch() {
                rebase.open(branch.name);
            }
        }),
    ))
    .into_element()
}

fn edit_dialog(state: Branches, on_change: impl Fn() + Clone + 'static) -> AnyElement {
    let base = match state.edit.get_untracked().as_deref() {
        Some(Edit::Tracking(plan)) => {
            return tracking_dialog(state, plan, on_change).into_element();
        }
        Some(Edit::Create { base, .. }) => Some(base.clone()),
        _ => None,
    };
    let creating = base.is_some();
    let title = move || match &base {
        Some(base) => t!("branches.newBranch.title", name = base),
        None => t!("branches.rename.title"),
    };
    let close = move || state.close_edit();
    let submit = on_change.clone();
    crate::ui::dialog()
        .label(title.clone())
        .on_cancel(close)
        .child(crate::ui::dialog_body_with_backdrop(
            view()
                .gap_3()
                .p_4()
                .child(crate::ui::dialog_heading(title, close))
                .child(creating.then(|| {
                    crate::ui::dialog_description(|| t!("branches.newBranch.description"))
                }))
                .child(
                    view().app_class("rounded-xl bg-background p-3").child(
                        crate::ui::focused_dialog_input(close)
                            .min_h(px(33.0))
                            .h(px(33.0))
                            .label(|| t!("branches.newBranch.name"))
                            .placeholder(|| t!("branches.newBranch.placeholder"))
                            .value(state.name)
                            .on_change(move |name: &str| state.name.set(name.to_owned()))
                            .on_submit(move |_: &str| state.apply_edit(submit.clone())),
                    ),
                )
                .child(crate::ui::dialog_form_actions(
                    crate::ui::dialog_cancel().w(relative(0.31)).on_press(close),
                    crate::ui::dialog_primary()
                        .child(text(move || {
                            if creating {
                                t!("branches.newBranch.create")
                            } else {
                                t!("branches.rename.confirm")
                            }
                        }))
                        .disabled(move || {
                            state.busy.get() || state.name.with(|name| name.trim().is_empty())
                        })
                        .on_press(move || state.apply_edit(on_change.clone())),
                )),
            480.0,
            false,
            close,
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
    let close = move || state.close_edit();
    crate::ui::dialog()
        .label(label.clone())
        .on_cancel(close)
        .child(crate::ui::dialog_body_with_backdrop(
            view()
                .p_4()
                .gap_3()
                .child(crate::ui::dialog_heading(label, close))
                .child(crate::ui::dialog_description(move || {
                    let upstream = current
                        .clone()
                        .unwrap_or_else(|| t!("branches.tracking.none"));
                    t!("branches.tracking.description", upstream = upstream)
                }))
                .child(
                    view().app_class("rounded-xl bg-background p-3").child(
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
                        .value(move || {
                            SelectValue::from(Some(SharedString::from(state.name.get())))
                        })
                        .on_change(move |value: &Option<SharedString>| {
                            if let Some(value) = value {
                                state.name.set(value.to_string());
                            }
                        }),
                    ),
                )
                .child(crate::ui::dialog_form_actions(
                    crate::ui::dialog_cancel().w(relative(0.31)).on_press(close),
                    crate::ui::dialog_primary()
                        .child(text(|| t!("branches.tracking.confirm")))
                        .disabled(state.busy)
                        .on_press(move || state.apply_edit(on_change.clone())),
                )),
            480.0,
            true,
            close,
        ))
}

fn branch_id(branch: &BranchInfo) -> String {
    let prefix = match branch.kind {
        BranchKind::Local => "local:",
        BranchKind::Remote => "remote:",
    };
    format!("{prefix}{}", branch.name)
}

fn branch_folder_id(group: &str, prefix: &str) -> String {
    format!("folder:{group}/{prefix}")
}

fn selected_branch_row(
    items: &[TreeItem],
    selected: Option<SharedString>,
    current: Option<SharedString>,
) -> Option<SharedString> {
    fn contains(items: &[TreeItem], id: &SharedString) -> bool {
        items
            .iter()
            .any(|item| &item.id == id || contains(&item.children, id))
    }

    selected.filter(|id| contains(items, id)).or(current)
}

fn branches_tree(entries: &[BranchInfo], local_label: &str) -> Vec<TreeItem> {
    let local_names: HashSet<_> = entries
        .iter()
        .filter(|branch| branch.kind == BranchKind::Local)
        .map(|branch| branch.name.as_str())
        .collect();
    let mut by_group = BTreeMap::<Option<&str>, Vec<(&str, &BranchInfo)>>::new();
    for branch in entries {
        let (group, short_name) = match branch.kind {
            BranchKind::Local => (None, branch.name.as_str()),
            BranchKind::Remote => {
                let (remote, short_name) = branch
                    .name
                    .split_once('/')
                    .unwrap_or((&branch.name, &branch.name));
                if local_names.contains(short_name) {
                    continue;
                }
                (Some(remote), short_name)
            }
        };
        by_group
            .entry(group)
            .or_default()
            .push((short_name, branch));
    }
    by_group
        .into_iter()
        .map(|(remote, branches)| {
            let group = remote.map_or_else(
                || LOCAL.to_owned(),
                |remote| format!("group:remote:{remote}"),
            );
            let name = remote.unwrap_or(local_label).to_uppercase();
            let count = branches.len();
            let mut roots = Vec::new();
            let mut folders = BTreeMap::<&str, Vec<TreeItem>>::new();
            for (name, branch) in branches {
                if let Some((prefix, leaf)) = name.split_once('/') {
                    folders
                        .entry(prefix)
                        .or_default()
                        .push(TreeItem::new(branch_id(branch), leaf.to_owned()));
                } else {
                    roots.push(TreeItem::new(branch_id(branch), name.to_owned()));
                }
            }
            roots.extend(folders.into_iter().map(|(prefix, leaves)| {
                TreeItem::new(
                    branch_folder_id(&group, prefix),
                    format!("{prefix} ({})", leaves.len()),
                )
                .children(leaves)
            }));
            TreeItem::new(group, format!("{name} ({count})")).children(roots)
        })
        .collect()
}

fn visible_branch_rows(items: &[TreeItem], expanded: &[SharedString]) -> usize {
    fn count(items: &[TreeItem], expanded: &HashSet<&str>) -> usize {
        items.len()
            + items
                .iter()
                .filter(|item| expanded.contains(item.id.as_ref()))
                .map(|item| count(&item.children, expanded))
                .sum::<usize>()
    }

    let set: HashSet<&str> = expanded.iter().map(SharedString::as_ref).collect();
    count(items, &set)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picker_branch(name: &str, is_current: bool) -> PickerBranch {
        PickerBranch {
            name: name.to_owned(),
            id: format!("local:{name}").into(),
            is_current,
        }
    }

    #[test]
    fn picker_submit_requires_an_explicit_or_unambiguous_target() {
        let branches = [
            picker_branch("team/main-fix", false),
            picker_branch("team/main", true),
            picker_branch("team/migrate", false),
        ];
        for query in ["", "  ", "team", "team/main"] {
            assert!(picker_target(&branches, None, query).is_none(), "{query:?}");
        }
        assert_eq!(
            picker_target(&branches, None, "team/migrate").map(|branch| branch.id.as_ref()),
            Some("local:team/migrate"),
        );
        assert_eq!(
            picker_target(&branches[..1], None, "fix").map(|branch| branch.id.as_ref()),
            Some("local:team/main-fix"),
        );
        assert!(picker_target(&branches[..1], None, "").is_none());
        assert_eq!(
            picker_target(&branches, Some("local:team/migrate"), "")
                .map(|branch| branch.id.as_ref()),
            Some("local:team/migrate"),
        );
        assert!(picker_target(&branches[..1], Some("local:stale"), "fix").is_none());
    }

    #[test]
    fn picker_navigation_reaches_virtual_rows_without_highlighting_the_current_branch() {
        let branches = (0..32)
            .map(|index| picker_branch(&format!("branch-{index}"), index == 1))
            .collect::<Vec<_>>();
        assert_eq!(picker_index(&branches, None, PickerMove::Down), Some(0));
        assert_eq!(
            picker_index(&branches, Some("local:branch-0"), PickerMove::Down),
            Some(2),
        );
        assert_eq!(
            picker_index(&branches, Some("local:branch-2"), PickerMove::Up),
            Some(0),
        );
        assert_eq!(picker_index(&branches, None, PickerMove::End), Some(31));
        assert_eq!(
            picker_index(&branches, Some("local:branch-31"), PickerMove::Home),
            Some(0),
        );
        assert!(picker_index(&branches[1..2], None, PickerMove::Down).is_none());
    }

    #[test]
    fn falls_back_to_current_when_checkout_hides_the_remote_row() {
        let remote: SharedString = "remote:origin/topic".into();
        let local: SharedString = "local:topic".into();
        let items =
            [TreeItem::new(LOCAL, "Local").children([TreeItem::new(local.clone(), "topic")])];

        assert_eq!(
            selected_branch_row(&items, Some(remote), Some(local.clone())),
            Some(local),
        );
    }

    #[test]
    fn groups_remotes_and_prefixes_like_the_legacy_sidebar() {
        let branch = |name: &str, kind| BranchInfo {
            name: name.to_owned(),
            kind,
            is_current: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            last_commit_sha: String::new(),
            last_commit_time: 0,
        };
        let items = branches_tree(
            &[
                branch("main", BranchKind::Local),
                branch("feature/team/task", BranchKind::Local),
                branch("origin/main", BranchKind::Remote),
                branch("origin/topic/one", BranchKind::Remote),
                branch("upstream/fix", BranchKind::Remote),
            ],
            "Local",
        );
        let [local, origin, upstream] = items.as_slice() else {
            panic!("expected the local group and two remotes")
        };
        assert_eq!(local.label.as_ref(), "LOCAL (2)");
        assert_eq!(local.children[1].children[0].label.as_ref(), "team/task");
        assert_eq!(origin.label.as_ref(), "ORIGIN (1)");
        assert_eq!(origin.children[0].children[0].label.as_ref(), "one");
        assert_eq!(upstream.children[0].label.as_ref(), "fix");
        assert_eq!(visible_branch_rows(&items, &[LOCAL.into()]), 5);
    }
}
