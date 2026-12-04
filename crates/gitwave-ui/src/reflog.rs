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
use nsh_base::{SelectItem, SelectValue, theme};
use nsh_core::{prelude::*, t};

use crate::ai_preview::AiPreview;

#[derive(Clone, Copy)]
pub(crate) struct Reflog {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    session: Signal<Option<Session>>,
    branch_scope: Signal<bool>,
    entries: Signal<Vec<ReflogEntry>>,
    selected: Signal<Option<usize>>,
    branch_name: Signal<String>,
    reset: Signal<Option<Arc<ResetPlan>>>,
    error: Signal<Option<SharedString>>,
    explanation: AiPreview,
}

#[derive(Clone)]
struct Session {
    repository: RepoRef,
    branch: Option<String>,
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
            reflog.reset.set(None);
            reflog.explanation.close();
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
                crate::chrome::resource_button()
                    .child(text(|| nsh_core::t!("app.sidebar.recovery")))
                    .disabled(move || {
                        self.busy.get()
                            || self.repository.with(|repo| {
                                repo.as_ref()
                                    .is_none_or(|repo| repo.status == RepoStatus::Missing)
                            })
                    })
                    .on_press(move || self.open()),
            )
            .child(dynamic(move || {
                self.session
                    .get()
                    .map(|session| self.editor(session, show_commit, refresh))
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
            match result {
                Ok(Ok((branch, entries))) => {
                    self.branch_scope.set(false);
                    self.show_entries(entries);
                    self.session.set(Some(Session { repository, branch }));
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn show_entries(self, entries: Result<Vec<ReflogEntry>, AppError>) {
        let (entries, error) = match entries {
            Ok(entries) => (entries, None),
            Err(error) => (Vec::new(), Some(error.to_string().into())),
        };
        let first = (!entries.is_empty()).then_some(0);
        self.entries.set(entries);
        self.error.set(error);
        self.select(first);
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

    fn editor(
        self,
        session: Session,
        show_commit: impl Fn(String) + Copy + 'static,
        refresh: impl Fn(Option<String>) + Copy + 'static,
    ) -> impl IntoElement {
        let branch = session.branch;
        let branch_label = branch.clone();
        let has_recovery_commit = move || {
            self.selected.get().is_some_and(|index| {
                self.entries
                    .with(|entries| entries.get(index).and_then(recovery_target).is_some())
            })
        };
        let mut scopes = vec![SelectItem::new("head", "HEAD")];
        if let Some(branch) = &branch {
            scopes.push(SelectItem::new(
                "branch",
                format!("Current branch ({branch})"),
            ));
        }
        crate::ui::dialog()
            .label(|| nsh_core::t!("app.sidebar.recovery"))
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("app.sidebar.recovery"),
                        move || self.close(),
                    ))
                    .child(
                        view()
                            .gap_3()
                            .style_when(move || self.explanation.active(), |style| style.hidden())
                            .child(
                                crate::ui::dialog_select("Reflog scope", move || {
                                    if self.branch_scope.get() {
                                        branch_label.as_ref().map(|branch| {
                                            format!("Current branch ({branch})").into()
                                        })
                                    } else {
                                        Some("HEAD".into())
                                    }
                                })
                                .items(scopes)
                                .value(move || {
                                    SelectValue::from(Some(SharedString::from(
                                        if self.branch_scope.get() {
                                            "branch"
                                        } else {
                                            "head"
                                        },
                                    )))
                                })
                                .disabled(self.busy)
                                .on_change(
                                    move |id: &Option<SharedString>| {
                                        self.set_scope(id.as_deref() == Some("branch"))
                                    },
                                ),
                            )
                            .child(dynamic(move || self.error.get().map(crate::ui::dialog_error)))
                            .child(
                                virtual_list(
                                    move || self.entries.with(Vec::len),
                                    move |row| {
                                        nsh_base::button().app_class("rounded-sm px-2 hover:bg-accent selected:bg-history-selection focus-visible:border focus-visible:border-ring")
                                            .w_full()
                                            .h(px(30.0))
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .style_when(
                                                move || self.selected.get() == Some(row.index()),
                                                |style| {
                                                    style
                                                        .bg(theme().accent)
                                                        .text_color(theme().accent_foreground)
                                                },
                                            )
                                            .child(text(move || {
                                                self.entries.with(|entries| {
                                                    entries
                                                        .get(row.index())
                                                        .map(|entry| {
                                                            short(&entry.new_oid).to_owned()
                                                        })
                                                        .unwrap_or_default()
                                                })
                                            }))
                                            .child(text(move || {
                                                self.entries.with(|entries| {
                                                    entries
                                                        .get(row.index())
                                                        .map(|entry| entry.message.clone())
                                                        .unwrap_or_default()
                                                })
                                            }))
                                            .disabled(self.busy)
                                            .on_press(move || self.select(Some(row.index())))
                                    },
                                )
                                .estimated_item_size(px(30.0))
                                .h(px(190.0)),
                            )
                            .child(dynamic(move || {
                                let selected = self.selected.get()?;
                                self.entries.with(|entries| {
                                    let entry = entries.get(selected)?;
                                    let target = recovery_target(entry)?;
                                    Some(text(format!(
                                        "Recovery commit {} · {}",
                                        short(target),
                                        entry.committer
                                    )))
                                })
                            }))
                            .child(text(|| nsh_core::t!("repo.reflog.recoveryBranch")))
                            .child(
                                crate::ui::dialog_input()
                                    .label(|| nsh_core::t!("repo.reflog.recoveryBranch"))
                                    .value(self.branch_name)
                                    .readonly(self.busy)
                                    .on_change(move |name: &str| {
                                        self.branch_name.set(name.to_owned())
                                    }),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        crate::ui::dialog_secondary()
                                            .child(text(|| t!("ai.preview.open")))
                                            .disabled(move || {
                                                self.busy.get()
                                                    || self.reset.with(Option::is_some)
                                                    || self.selected.with(Option::is_none)
                                            })
                                            .on_press(move || self.explain(false)),
                                    )
                                    .child(
                                        crate::ui::dialog_secondary()
                                            .child(text(|| t!("repo.reflog.aiExplain")))
                                            .disabled(move || {
                                                self.busy.get()
                                                    || self.reset.with(Option::is_some)
                                                    || self.selected.with(Option::is_none)
                                            })
                                            .on_press(move || self.explain(true)),
                                    )
                                    .child(
                                        crate::ui::dialog_secondary()
                                            .child(text(|| {
                                                nsh_core::t!("app.workbench.viewCommit")
                                            }))
                                            .disabled(move || {
                                                self.busy.get() || !has_recovery_commit()
                                            })
                                            .on_press(move || {
                                                if let Some(commit) = self.recovery_commit() {
                                                    self.close();
                                                    show_commit(commit);
                                                }
                                            }),
                                    )
                                    .child(
                                        crate::ui::dialog_secondary()
                                            .child(text(|| {
                                                nsh_core::t!("repo.reflog.createBranchTitle")
                                            }))
                                            .disabled(move || {
                                                self.busy.get()
                                                    || self.reset.with(Option::is_some)
                                                    || !has_recovery_commit()
                                                    || self
                                                        .branch_name
                                                        .with(|name| name.trim().is_empty())
                                            })
                                            .on_press(move || {
                                                if let Some(commit) = self.recovery_commit() {
                                                    let name = self
                                                        .branch_name
                                                        .get_untracked()
                                                        .trim()
                                                        .to_owned();
                                                    self.apply(
                                                        Recovery::Branch { name, commit },
                                                        refresh,
                                                    );
                                                }
                                            }),
                                    )
                                    .child(
                                        crate::ui::dialog_danger()
                                            .child(text(|| nsh_core::t!("repo.reflog.resetHere")))
                                            .disabled(move || {
                                                branch.is_none()
                                                    || self.busy.get()
                                                    || !has_recovery_commit()
                                                    || self.reset.with(Option::is_some)
                                            })
                                            .on_press(move || self.prepare_reset()),
                                    )
                                    .child(
                                        crate::ui::dialog_secondary()
                                            .child(text(|| nsh_core::t!("common.close")))
                                            .disabled(self.busy)
                                            .on_press(move || self.close()),
                                    ),
                            )
                            .child(dynamic(move || {
                                self.reset.get().map(|plan| {
                            crate::ui::confirm(
                                format!(
                                    "Reset {} to {}? This can discard staged and unstaged changes.",
                                    plan.branch(),
                                    short(&plan.target().to_string())
                                ),
                                "Hard Reset",
true,
                                move || self.apply(Recovery::Reset(Arc::clone(&plan)), refresh),
                                move || self.reset.set(None),
                            )
                        })
                            })),
                    )
                    .child(dynamic(move || {
                        self.explanation.active().then(|| self.explanation.panel())
                    })),
                620.0,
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
                    Ok(Ok(plan)) => self.reset.set(Some(Arc::new(plan))),
                    Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                    Err(error) => self.error.set(Some(error.to_string().into())),
                }
            }
        });
    }

    fn apply(self, action: Recovery, refresh: impl Fn(Option<String>) + Copy + 'static) {
        let Some((context, session)) = self
            .context
            .get_untracked()
            .zip(self.session.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&session.repository) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let target = session.repository.clone();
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
                    self.close();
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
            self.explanation.close();
            self.session.set(None);
            self.reset.set(None);
        }
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.repository.with_untracked(|repo| {
            repo.as_ref()
                .is_some_and(|repo| repo.id == target.id && repo.path == target.path)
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
