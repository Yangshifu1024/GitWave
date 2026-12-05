use std::sync::Arc;

use gitwave_core::{
    application::{
        AppContext,
        branch_checkout::reset::{ResetOutcome, ResetPlan, prepare_reset, reset_prepared},
        use_cases::{ai_preview::AiTask, selected_repo_path},
    },
    domain::{
        error::AppError,
        error_codes::usecases,
        workspace::{RepoRef, RepoStatus},
    },
    infrastructure::git::{
        branch::create_branch,
        reflog::{ReflogEntry, list_reflog},
    },
};
use nsh_base::button;
use nsh_core::{prelude::*, t};

use crate::{ai_preview::AiPreview, chrome};

#[derive(Clone, Copy)]
pub(crate) struct Reflog {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    session: Signal<Option<Session>>,
    expanded: Signal<bool>,
    creating: Signal<Option<RecoveryBranch>>,
    branch_scope: Signal<bool>,
    entries: Signal<Vec<ReflogEntry>>,
    selected: Signal<Option<usize>>,
    branch_name: Signal<String>,
    reset: Signal<Option<RecoveryReset>>,
    error: Signal<Option<SharedString>>,
    explanation: AiPreview,
}

#[derive(Clone)]
struct Session {
    repository: RepoRef,
    branch: Option<String>,
}

#[derive(Clone)]
struct RecoveryBranch {
    repository: RepoRef,
    commit: String,
    recovers_previous: bool,
}

#[derive(Clone)]
struct RecoveryReset {
    repository: RepoRef,
    plan: Arc<ResetPlan>,
}

enum Recovery {
    Branch { name: String, commit: String },
    Reset(Arc<ResetPlan>),
}

impl Reflog {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        let reflog = Self {
            owner: Owner::current(),
            context,
            repository,
            busy,
            notice,
            session: signal_with(None, SignalEquals::Never),
            expanded: signal(false),
            creating: signal_with(None, SignalEquals::Never),
            branch_scope: signal(false),
            entries: signal_with(Vec::new(), SignalEquals::Never),
            selected: signal(None),
            branch_name: signal(String::new()),
            reset: signal_with(None, SignalEquals::Never),
            error: signal(None),
            explanation: AiPreview::new(repository),
        };
        effect(move || {
            let _ = repository.get();
            reflog.session.set(None);
            reflog.expanded.set(false);
            reflog.creating.set(None);
            reflog.reset.set(None);
            reflog.explanation.close();
            reflog.show_entries(Ok(Vec::new()));
        });
        reflog
    }

    pub(crate) fn controls(
        self,
        show_commit: impl Fn(String) + Copy + 'static,
        refresh: impl Fn(Option<String>) + Copy + 'static,
    ) -> impl IntoElement {
        view()
            .child(
                chrome::resource_disclosure(self.expanded, chrome::glyph::CLOCK, || {
                    t!("app.sidebar.recovery")
                })
                .disabled(move || {
                    self.busy.get()
                        || self.repository.with(|repo| {
                            repo.as_ref()
                                .is_none_or(|repo| repo.status == RepoStatus::Missing)
                        })
                })
                .on_press(move || {
                    if self.expanded.get_untracked() {
                        self.close();
                    } else {
                        self.open();
                    }
                }),
            )
            .child(dynamic(move || {
                self.expanded
                    .get()
                    .then(|| self.sidebar_entries(show_commit))
            }))
            .child(dynamic(move || {
                self.creating
                    .get()
                    .map(|branch| self.branch_dialog(branch, refresh))
            }))
            .child(dynamic(move || {
                self.reset
                    .get()
                    .map(|plan| self.reset_dialog(plan, refresh))
            }))
            .child(dynamic(move || {
                self.explanation.active().then(|| {
                    crate::ui::dialog()
                        .label(|| t!("repo.reflog.aiExplain"))
                        .on_cancel(move || self.explanation.close())
                        .child(crate::ui::dialog_body(self.explanation.panel(), 620.0))
                })
            }))
    }

    fn open(self) {
        let Some((context, repository)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.expanded.set(true);
        self.show_entries(Ok(Vec::new()));
        self.busy.set(true);
        let target = repository.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let path = checked_path(&context, &target)?;
                let repo = context.open_repo(&path)?;
                let branch = repo
                    .head()
                    .ok()
                    .filter(|head| head.is_branch())
                    .and_then(|head| head.shorthand().ok().map(str::to_owned));
                Ok::<_, AppError>((branch, list_reflog(&repo, "HEAD")))
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&repository) {
                return;
            }
            let (branch, entries) = match result {
                Ok(Ok((branch, entries))) => (branch, entries),
                Ok(Err(error)) => (None, Err(error)),
                Err(error) => {
                    self.error.set(Some(error.to_string().into()));
                    return;
                }
            };
            self.branch_scope.set(false);
            self.show_entries(entries);
            self.session.set(Some(Session { repository, branch }));
        });
    }

    fn show_entries(self, entries: Result<Vec<ReflogEntry>, AppError>) {
        let (entries, error) = match entries {
            Ok(entries) => (entries, None),
            Err(error) => (Vec::new(), Some(error.to_string().into())),
        };
        self.entries.set(entries);
        self.error.set(error);
        self.select(None);
    }

    fn set_scope(self, branch_scope: bool) {
        let Some((context, session)) = self
            .context
            .get_untracked()
            .zip(self.session.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || self.branch_scope.get_untracked() == branch_scope {
            return;
        }
        let reference = if branch_scope {
            let Some(branch) = session.branch else { return };
            branch
        } else {
            "HEAD".to_owned()
        };
        self.busy.set(true);
        self.branch_scope.set(branch_scope);
        self.show_entries(Ok(Vec::new()));
        let target = session.repository.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let path = checked_path(&context, &target)?;
                list_reflog(&context.open_repo(&path)?, &reference)
            })
            .await;
            self.busy.set(false);
            if self.is_current(&session.repository) {
                match result {
                    Ok(result) => self.show_entries(result),
                    Err(error) => self.error.set(Some(error.to_string().into())),
                }
            }
        });
    }

    fn select(self, index: Option<usize>) {
        self.selected.set(index);
        self.creating.set(None);
        self.reset.set(None);
        self.explanation.close();
        let name = self
            .recovery_commit()
            .map(|commit| format!("recovery-{}", short(&commit)))
            .unwrap_or_default();
        self.branch_name.set(name);
    }

    fn explain(self, direct: bool) {
        if self.busy.get_untracked() || self.reset.with_untracked(Option::is_some) {
            return;
        }
        let entry = self.selected.get_untracked().and_then(|index| {
            self.entries
                .with_untracked(|entries| entries.get(index).cloned())
        });
        let (Some(context), Some(session), Some(entry)) = (
            self.context.get_untracked(),
            self.session.get_untracked(),
            entry,
        ) else {
            return;
        };
        if !self.is_current(&session.repository) {
            return;
        }
        let task = AiTask::Reflog {
            old_oid: entry.old_oid,
            new_oid: entry.new_oid,
            action: entry.action,
            message: entry.message,
        };
        if direct {
            self.explanation.explain(context, session.repository, task);
        } else {
            self.explanation.open(context, session.repository, task);
        }
    }

    fn recovery_commit(self) -> Option<String> {
        let index = self.selected.get_untracked()?;
        self.entries.with_untracked(|entries| {
            entries
                .get(index)
                .and_then(recovery_target)
                .map(str::to_owned)
        })
    }

    fn sidebar_entries(self, show_commit: impl Fn(String) + Copy + 'static) -> impl IntoElement {
        let scope_button = move |label: String, branch| {
            button()
                .app_class("rounded-sm px-2 py-1 text-[11px] hover:bg-sidebar-accent selected:bg-row-selection selected:hover:bg-row-selection focus-visible:border-ring")
                .selected(move || self.branch_scope.get() == branch)
                .disabled(self.busy)
                .child(text(label))
                .on_press(move || self.set_scope(branch))
        };
        view()
            .gap_1()
            .child(dynamic(move || {
                let branch = self.session.get().and_then(|session| session.branch)?;
                Some(
                    view()
                        .flex_row()
                        .gap_1()
                        .child(scope_button("HEAD".to_owned(), false))
                        .child(scope_button(branch, true)),
                )
            }))
            .child(dynamic(move || {
                self.error.get().map(crate::ui::dialog_error)
            }))
            .child(dynamic(move || {
                let count = self.entries.with(Vec::len);
                if count == 0 {
                    return (!self.busy.get() && self.error.with(Option::is_none)).then(|| {
                        chrome::empty_resource(|| t!("repo.reflog.empty")).into_element()
                    });
                }
                Some(
                    virtual_list(
                        move || self.entries.with(Vec::len),
                        move |row| self.row(row.index()),
                    )
                    .estimated_item_size(px(28.0))
                    .h(px(count.min(10) as f32 * 28.0))
                    .into_element(),
                )
            }))
            .child(dynamic(move || {
                let index = self.selected.get()?;
                let entry = self.entries.with(|entries| entries.get(index).cloned())?;
                Some(self.entry_details(entry, show_commit))
            }))
    }

    fn row(self, index: usize) -> impl IntoElement {
        let action = move || {
            self.entries.with(|entries| {
                entries
                    .get(index)
                    .map(|entry| t!(reflog_action(&entry.action)))
                    .unwrap_or_default()
            })
        };
        let when = move || {
            self.entries.with(|entries| {
                entries
                    .get(index)
                    .and_then(|entry| chrono::DateTime::from_timestamp(entry.time, 0))
                    .map(|time| {
                        time.with_timezone(&chrono::Local)
                            .format("%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default()
            })
        };
        button()
            .app_class("group/reflog-row h-7 w-full min-w-0 flex-row items-center gap-1 rounded-sm px-2 text-[11px] hover:bg-sidebar-accent selected:bg-row-selection selected:hover:bg-row-selection focus-visible:border-ring")
            .selected(move || self.selected.get() == Some(index))
            .disabled(self.busy)
            .child(text(action).app_class("shrink-0 font-medium"))
            .child(
                text(move || {
                    self.entries.with(|entries| entries.get(index).map(|entry| entry.message.clone()).unwrap_or_default())
                })
                .min_w(px(0.0))
                .truncate()
                .flex_1()
                .app_class("text-workbench-muted group-selected/reflog-row:text-foreground"),
            )
            .child(text(when).app_class("shrink-0 text-[10px] text-workbench-muted group-selected/reflog-row:text-foreground"))
            .on_press(move || {
                let selected = self.selected.get_untracked();
                self.select((selected != Some(index)).then_some(index));
            })
    }

    fn entry_details(
        self,
        entry: ReflogEntry,
        show_commit: impl Fn(String) + Copy + 'static,
    ) -> impl IntoElement {
        let action = reflog_action(&entry.action);
        let previous = matches!(entry.action.as_str(), "reset" | "amend");
        let reset_key = if previous {
            "repo.reflog.resetBackHere"
        } else {
            "repo.reflog.resetHere"
        };
        let can_recover = recovery_target(&entry).is_some();
        view()
            .min_w(px(0.0))
            .gap_1()
            .app_class("rounded-md border border-sidebar-border p-2 text-[11px]")
            .child(text(move || format!("{} · {}", t!(action), entry.message)))
            .child(previous.then(|| {
                text(|| t!("repo.reflog.resetSuggestion")).app_class("text-muted-foreground")
            }))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        chrome::panel_action()
                            .child(text(|| t!("repo.reflog.recoveryBranch")))
                            .disabled(move || self.busy.get() || !can_recover)
                            .on_press(move || self.open_branch()),
                    )
                    .child(
                        chrome::panel_action()
                            .child(text(move || t!(reset_key)))
                            .disabled(move || {
                                self.busy.get()
                                    || !can_recover
                                    || self.session.with(|session| {
                                        session
                                            .as_ref()
                                            .is_none_or(|session| session.branch.is_none())
                                    })
                            })
                            .on_press(move || self.prepare_reset()),
                    )
                    .child(
                        chrome::panel_action()
                            .child(text(|| t!("repo.reflog.aiExplain")))
                            .disabled(self.busy)
                            .on_press(move || self.explain(true)),
                    )
                    .child(
                        chrome::panel_action()
                            .child(text(|| t!("ai.preview.open")))
                            .disabled(self.busy)
                            .on_press(move || self.explain(false)),
                    )
                    .child(
                        chrome::panel_action()
                            .child(text(|| t!("app.workbench.viewCommit")))
                            .disabled(move || self.busy.get() || !can_recover)
                            .on_press(move || {
                                if let Some(commit) = self.recovery_commit() {
                                    show_commit(commit);
                                }
                            }),
                    ),
            )
    }

    fn open_branch(self) {
        if self.busy.get_untracked() {
            return;
        }
        if let Some((session, commit)) = self.session.get_untracked().zip(self.recovery_commit())
            && self.is_current(&session.repository)
        {
            self.creating.set(Some(RecoveryBranch {
                repository: session.repository,
                commit,
                recovers_previous: self.selected.get_untracked().is_some_and(|index| {
                    self.entries.with_untracked(|entries| {
                        entries
                            .get(index)
                            .is_some_and(|entry| matches!(entry.action.as_str(), "reset" | "amend"))
                    })
                }),
            }));
        }
    }

    fn branch_dialog(
        self,
        branch: RecoveryBranch,
        refresh: impl Fn(Option<String>) + Copy + 'static,
    ) -> impl IntoElement {
        let oid = short(&branch.commit).to_owned();
        let description = move || {
            if branch.recovers_previous {
                t!("repo.reflog.branchPreviousAt", oid = &oid)
            } else {
                t!("repo.reflog.branchCurrentAt", oid = &oid)
            }
        };
        let close = move || {
            if !self.busy.get_untracked() {
                self.creating.set(None);
                self.error.set(None);
            }
        };
        let submit = move || {
            if self.creating.with_untracked(|current| {
                current.as_ref().is_some_and(|current| {
                    current.repository == branch.repository && current.commit == branch.commit
                })
            }) {
                let name = self.branch_name.get_untracked().trim().to_owned();
                if !name.is_empty() {
                    self.apply(
                        branch.repository.clone(),
                        Recovery::Branch {
                            name,
                            commit: branch.commit.clone(),
                        },
                        refresh,
                    );
                }
            }
        };
        let submit_input = submit.clone();
        crate::ui::dialog()
            .label(|| t!("repo.reflog.createBranchTitle"))
            .on_cancel(close)
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(
                        || t!("repo.reflog.createBranchTitle"),
                        close,
                    ))
                    .child(crate::ui::dialog_description(description))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| t!("repo.reflog.recoveryBranch"))
                            .value(self.branch_name)
                            .readonly(self.busy)
                            .on_change(move |name: &str| self.branch_name.set(name.to_owned()))
                            .on_submit(move |name: &str| {
                                self.branch_name.set(name.to_owned());
                                submit_input();
                            }),
                    )
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| t!("common.cancel")))
                                    .disabled(self.busy)
                                    .on_press(close),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| t!("repo.reflog.createBranchButton")))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.branch_name.with(|name| name.trim().is_empty())
                                    })
                                    .on_press(submit),
                            ),
                    ),
                440.0,
            ))
    }

    fn reset_dialog(
        self,
        reset: RecoveryReset,
        refresh: impl Fn(Option<String>) + Copy + 'static,
    ) -> impl IntoElement {
        let close = move || {
            if !self.busy.get_untracked() {
                self.reset.set(None);
            }
        };
        let label = t!(
            "repo.reflog.resetTitle",
            name = reset.plan.branch(),
            oid = short(&reset.plan.target().to_string())
        );
        crate::ui::dialog()
            .label(label.clone())
            .on_cancel(close)
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(label, close))
                    .child(crate::ui::dialog_description(|| {
                        t!("repo.reflog.resetDescription")
                    }))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| t!("common.cancel")))
                                    .disabled(self.busy)
                                    .on_press(close),
                            )
                            .child(
                                crate::ui::dialog_danger()
                                    .child(text(|| t!("repo.reflog.resetConfirm")))
                                    .disabled(self.busy)
                                    .on_press(move || {
                                        if self.reset.with_untracked(|current| {
                                            current.as_ref().is_some_and(|current| {
                                                current.repository == reset.repository
                                                    && Arc::ptr_eq(&current.plan, &reset.plan)
                                            })
                                        }) {
                                            self.apply(
                                                reset.repository.clone(),
                                                Recovery::Reset(Arc::clone(&reset.plan)),
                                                refresh,
                                            );
                                        }
                                    }),
                            ),
                    ),
                440.0,
            ))
    }

    fn prepare_reset(self) {
        let Some(((context, session), commit)) = self
            .context
            .get_untracked()
            .zip(self.session.get_untracked())
            .zip(self.recovery_commit())
        else {
            return;
        };
        let Some(branch) = session.branch else { return };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let target = session.repository.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                checked_path(&context, &target)?;
                prepare_reset(&context, &target.workspace_id, &target.id, &branch, &commit)
            })
            .await;
            self.busy.set(false);
            if self.is_current(&session.repository) {
                match result {
                    Ok(Ok(plan)) => self.reset.set(Some(RecoveryReset {
                        repository: session.repository,
                        plan: Arc::new(plan),
                    })),
                    Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                    Err(error) => self.error.set(Some(error.to_string().into())),
                }
            }
        });
    }

    fn apply(
        self,
        target: RepoRef,
        action: Recovery,
        refresh: impl Fn(Option<String>) + Copy + 'static,
    ) {
        let Some((context, session)) = self
            .context
            .get_untracked()
            .zip(self.session.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || session.repository != target || !self.is_current(&target) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || match action {
                Recovery::Branch { name, commit } => {
                    let path = checked_path(&context, &target)?;
                    create_branch(&context.open_repo(&path)?, &name, &commit, false)?;
                    Ok::<_, AppError>((None, format!("Created recovery branch {name}")))
                }
                Recovery::Reset(plan) => {
                    let oid = plan.target().to_string();
                    let notice = match reset_prepared(&context, &plan)? {
                        ResetOutcome::Complete => {
                            format!("Reset {} to {}", plan.branch(), short(&oid))
                        }
                        ResetOutcome::BackupKept(error) => format!(
                            "Reset {}. The backup stash was kept. {error}",
                            plan.branch()
                        ),
                    };
                    Ok((Some(oid), notice))
                }
            })
            .await;
            self.busy.set(false);
            self.reset.set(None);
            if !self.is_current(&session.repository) {
                return;
            }
            match result {
                Ok(Ok((commit, notice))) => {
                    self.creating.set(None);
                    self.select(None);
                    if commit.is_some() {
                        self.open();
                    }
                    refresh(commit);
                    self.notice.set(notice.into());
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn close(self) {
        if !self.busy.get_untracked() {
            self.session.set(None);
            self.expanded.set(false);
            self.show_entries(Ok(Vec::new()));
        }
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.repository.with_untracked(|repo| {
            repo.as_ref().is_some_and(|repo| {
                repo.id == target.id
                    && repo.path == target.path
                    && repo.workspace_id == target.workspace_id
            })
        })
    }
}

fn checked_path(context: &AppContext, target: &RepoRef) -> Result<String, AppError> {
    let path = selected_repo_path(context, &target.workspace_id, &target.id)?;
    if path != target.path {
        return Err(AppError::protocol(
            usecases::REPO_NOT_FOUND,
            "Repository path changed. Reopen the reflog.",
        ));
    }
    Ok(path)
}

fn reflog_action(action: &str) -> &'static str {
    match action {
        "commit" => "repo.reflog.actions.commit",
        "initial_commit" => "repo.reflog.actions.initialCommit",
        "amend" => "repo.reflog.actions.amend",
        "checkout" => "repo.reflog.actions.checkout",
        "reset" => "repo.reflog.actions.reset",
        "merge" => "repo.reflog.actions.merge",
        "rebase" => "repo.reflog.actions.rebase",
        "pull" => "repo.reflog.actions.pull",
        "push" => "repo.reflog.actions.push",
        "branch" => "repo.reflog.actions.branch",
        "revert" => "repo.reflog.actions.revert",
        "cherry_pick" => "repo.reflog.actions.cherryPick",
        "stash" => "repo.reflog.actions.stash",
        "clone" => "repo.reflog.actions.clone",
        _ => "repo.reflog.actions.other",
    }
}

fn recovery_target(entry: &ReflogEntry) -> Option<&str> {
    let oid = match entry.action.as_str() {
        "reset" | "amend" => &entry.old_oid,
        _ => &entry.new_oid,
    };
    oid.bytes().any(|byte| byte != b'0').then_some(oid)
}

fn short(oid: &str) -> &str {
    oid.get(..7).unwrap_or(oid)
}
