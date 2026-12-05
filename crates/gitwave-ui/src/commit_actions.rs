use std::sync::Arc;

use gitwave_core::{
    application::{
        AppContext,
        branch_checkout::commit_rewrite::{
            CommitRewritePlan, prepare_cherry_pick, prepare_revert, rewrite_prepared,
        },
        branch_checkout::{
            CheckoutChoice, CheckoutPlan, CheckoutPreparation, CheckoutStash, checkout_clean,
            checkout_dirty, prepare_commit_checkout,
        },
        use_cases::{ai_preview::AiTask, selected_repo_path},
    },
    domain::{error::AppError, error_codes::git, history::CommitDetails, workspace::RepoRef},
};
use nsh_base::{menu, menu_item, menu_separator};
use nsh_core::{prelude::*, t};

use crate::{
    ai_preview::AiPreview,
    operation_log::{OperationLog, State as LogState},
    ui,
};

#[derive(Clone, Copy)]
pub(crate) struct CommitActions {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    details: Signal<Option<CommitDetails>>,
    show_changes: Signal<bool>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    log: OperationLog,
    confirmation: Signal<Option<Confirmation>>,
    explanation: AiPreview,
    explaining: Signal<bool>,
}

#[derive(Clone, Copy)]
enum Operation {
    Checkout,
    CherryPick,
    Revert,
}

impl Operation {
    fn key(self) -> &'static str {
        match self {
            Self::Checkout => "commits.menu.checkoutCommit",
            Self::CherryPick => "commits.action.cherryPick",
            Self::Revert => "commits.action.revert",
        }
    }

    fn label(self) -> String {
        t!(self.key())
    }
}

#[derive(Clone)]
enum Prepared {
    Checkout(Arc<CheckoutPlan>),
    Rewrite(Arc<CommitRewritePlan>),
}

#[derive(Clone)]
struct Confirmation {
    operation: Operation,
    plan: Prepared,
    source: String,
    subject: String,
    repository: RepoRef,
}

impl CommitActions {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        details: Signal<Option<CommitDetails>>,
        show_changes: Signal<bool>,
        busy: Signal<bool>,
        log: OperationLog,
        notice: Signal<SharedString>,
    ) -> Self {
        let actions = Self {
            owner: Owner::current(),
            context,
            repository,
            details,
            show_changes,
            busy,
            notice,
            log,
            confirmation: signal_with(None, SignalEquals::Never),
            explanation: AiPreview::new(repository),
            explaining: signal(false),
        };
        effect(move || {
            repository.with(|_| {});
            details.with(|_| {});
            let _ = show_changes.get();
            actions.confirmation.set(None);
            actions.explanation.close();
        });
        actions
    }

    pub(crate) fn controls(
        self,
        finished: impl Fn(Option<String>) + Copy + 'static,
    ) -> impl IntoElement {
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(crate::chrome::panel_action()
                .child(text(|| t!("ai.preview.open")))
                .disabled(move || self.details.with(Option::is_none))
                .on_press(move || self.explain(false)),
            )
            .child(crate::chrome::panel_action()
                .accessibility_label(|| Some(t!("commits.header.explainAria").into()))
                .child(text(|| t!("commits.header.explain")))
                .disabled(move || self.details.with(Option::is_none))
                .on_press(move || self.explain(true)),
            )
            .child(menu()
                .trigger(crate::chrome::title_action()
                    .child(text(|| t!("commits.header.moreActions")))
                    .child(crate::chrome::icon(crate::chrome::glyph::CHEVRON, 12.0)),
                )
                .popup_class("rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-lg")
                .children([
                    Operation::Checkout,
                    Operation::CherryPick,
                    Operation::Revert,
                ].map(|operation| {
                    menu_item()
                        .app_class("rounded-sm px-2 py-1 hover:bg-accent focus:bg-accent disabled:opacity-40")
                        .child(text(move || format!("{}…", operation.label())))
                        .disabled(move || self.busy.get() || self.details.with(Option::is_none))
                        .on_select(move || self.prepare(operation, finished))
                }))
                .child(menu_separator().app_class("my-1 h-px bg-border"))
                .children([false, true].map(|full| {
                    menu_item()
                        .app_class("rounded-sm px-2 py-1 hover:bg-accent focus:bg-accent")
                        .child(text(move || if full { t!("commits.menu.copyInfo") } else { t!("commits.menu.copySha") }))
                        .on_select(move || {
                            if let Some(details) = self.details.get_untracked() {
                                let copied = if full {
                                    format!("{}
{} <{}>

{}", details.sha, details.author, details.author_email, details.message_full)
                                } else {
                                    details.sha
                                };
                                drop(nsh_core::element::set_clipboard(copied));
                                self.notice.set(t!("commits.menu.copied").into());
                            }
                        })
                })),
            )
            .child(dynamic(move || {
                self.confirmation
                    .get()
                    .map(|confirmation| self.confirmation_dialog(confirmation, finished))
            }))
            .child(dynamic(move || {
                self.explanation.active().then(|| {
                    let title = move || {
                        if self.explaining.get() {
                            self.details.with(|details| {
                                let Some(commit) = details else {
                                    return t!("commits.header.explainTitle");
                                };
                                let subject = commit.message_full.lines().next().unwrap_or_default().trim();
                                let title = if subject.is_empty() {
                                    t!("commits.explain.titleWithSha", sha = short(&commit.sha))
                                } else {
                                    t!("commits.explain.titleWithSubject", subject = subject)
                                };
                                let mut chars = title.chars();
                                let head: String = chars.by_ref().take(77).collect();
                                if chars.next().is_some() { format!("{head}…") } else { title }
                            })
                        } else {
                            t!("ai.preview.open")
                        }
                    };
                    ui::dialog()
                        .label(title)
                        .on_cancel(move || self.explanation.close())
                        .child(ui::dialog_body(
                            view().p_4().gap_3()
                                .child(text(title).app_class("text-[15.5px] leading-6 font-medium"))
                                .child(dynamic(move || {
                                    if self.explaining.get() {
                                        self.explanation.commit_explanation_panel(move || self.explain(true)).into_element()
                                    } else {
                                        self.explanation.prompt_dialog_panel().into_element()
                                    }
                                })),
                            720.0,
                        ))
                })
            }))
    }

    fn explain(self, direct: bool) {
        if self.show_changes.get_untracked() {
            return;
        }
        let (Some(context), Some(repo), Some(sha)) = (
            self.context.get_untracked(),
            self.repository.get_untracked(),
            self.details
                .with_untracked(|details| details.as_ref().map(|commit| commit.sha.clone())),
        ) else {
            return;
        };
        self.explaining.set(direct);
        let task = AiTask::Commit { sha };
        if direct {
            self.explanation.explain(context, repo, task);
        } else {
            self.explanation.open(context, repo, task);
        }
    }

    fn prepare(self, operation: Operation, finished: impl Fn(Option<String>) + Copy + 'static) {
        let source = self.details.with_untracked(|details| {
            details.as_ref().map(|commit| {
                (
                    commit.sha.clone(),
                    commit
                        .message_full
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                )
            })
        });
        let Some(((context, repo), (source, subject))) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
            .zip(source)
        else {
            return;
        };
        if self.busy.get_untracked() || self.show_changes.get_untracked() {
            return;
        }
        self.busy.set(true);
        let target = repo.clone();
        let oid = source.clone();
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                if selected_repo_path(&context, &target.workspace_id, &target.id)? != target.path {
                    let code = match operation {
                        Operation::Checkout => git::CHECKOUT_CHANGED,
                        Operation::CherryPick => git::CHERRY_PICK_TARGET_CHANGED,
                        Operation::Revert => git::REVERT_TARGET_CHANGED,
                    };
                    return Err(AppError::version_conflict(
                        code,
                        "The repository moved. Reopen the confirmation.",
                    ));
                }
                let workspace = &target.workspace_id;
                let id = &target.id;
                match operation {
                    Operation::Checkout => {
                        match prepare_commit_checkout(&context, workspace, id, &oid)? {
                            CheckoutPreparation::Ready(plan) => {
                                Ok(Some(Prepared::Checkout(Arc::from(plan))))
                            }
                            CheckoutPreparation::Current => Ok(None),
                            CheckoutPreparation::Blocked { reason, .. } => {
                                Err(ui::checkout_blocked(reason))
                            }
                        }
                    }
                    Operation::CherryPick => prepare_cherry_pick(&context, workspace, id, &oid)
                        .map(|plan| Some(Prepared::Rewrite(Arc::new(plan)))),
                    Operation::Revert => prepare_revert(&context, workspace, id, &oid)
                        .map(|plan| Some(Prepared::Rewrite(Arc::new(plan)))),
                }
            })
            .await;
            self.busy.set(false);
            if !self.can_confirm(&repo, &source) {
                return;
            }
            match result {
                Ok(Ok(Some(plan))) => {
                    let clean_checkout =
                        matches!(&plan, Prepared::Checkout(plan) if plan.change_count() == 0);
                    let confirmation = Confirmation {
                        operation,
                        plan,
                        source,
                        subject,
                        repository: repo,
                    };
                    if clean_checkout {
                        self.apply(confirmation, None, finished);
                    } else {
                        self.confirmation.set(Some(confirmation));
                    }
                }
                Ok(Ok(None)) => self
                    .notice
                    .set(format!("Already at {}", short(&source)).into()),
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn confirmation_dialog(
        self,
        confirmation: Confirmation,
        finished: impl Fn(Option<String>) + Copy + 'static,
    ) -> impl IntoElement {
        let sha = short(&confirmation.source);
        let subject = &confirmation.subject;
        let (title, description, choices) = match (&confirmation.plan, confirmation.operation) {
            (Prepared::Checkout(plan), _) => {
                let count = plan.change_count();
                let key = if count == 1 {
                    "branches.switch.dirtyDescription_one"
                } else {
                    "branches.switch.dirtyDescription_other"
                };
                (
                    t!("branches.switch.dirtyTitle", name = plan.local_name()),
                    t!(key, count = count),
                    vec![
                        (
                            "branches.switch.discard",
                            Some(CheckoutChoice::Discard),
                            3.0,
                            true,
                        ),
                        (
                            "branches.switch.stashAndSwitch",
                            Some(CheckoutChoice::StashAndSwitch),
                            4.0,
                            false,
                        ),
                    ],
                )
            }
            (Prepared::Rewrite(_), Operation::Revert) => (
                t!("commits.revert.confirmTitle", sha = sha),
                t!("commits.revert.confirmDescription", subject = subject),
                vec![("commits.action.revert", None, 7.0, true)],
            ),
            (Prepared::Rewrite(_), _) => (
                t!("commits.cherryPick.confirmTitle", sha = sha),
                t!("commits.cherryPick.confirmDescription", subject = subject),
                vec![("commits.action.cherryPick", None, 7.0, false)],
            ),
        };
        let dismiss = move || self.confirmation.set(None);
        ui::dialog()
            .label(title.clone())
            .on_cancel(dismiss)
            .child(ui::dialog_body(
                view()
                    .p_4()
                    .gap_3()
                    .child(ui::dialog_heading(title, dismiss))
                    .child(
                        view()
                            .gap(px(35.0))
                            .child(ui::dialog_description(description))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(
                                        ui::dialog_cancel()
                                            .min_w(px(0.0))
                                            .flex_1()
                                            .flex_grow(3.0)
                                            .on_press(dismiss),
                                    )
                                    .children(choices.into_iter().map(
                                        |(key, choice, grow, danger)| {
                                            let button = if danger {
                                                ui::dialog_danger()
                                            } else {
                                                ui::dialog_primary()
                                            };
                                            button
                                                .min_w(px(0.0))
                                                .flex_1()
                                                .flex_grow(grow)
                                                .child(text(move || t!(key)))
                                                .disabled(self.busy)
                                                .on_press(move || {
                                                    if let Some(confirmation) =
                                                        self.confirmation.get_untracked()
                                                    {
                                                        self.apply(confirmation, choice, finished);
                                                    }
                                                })
                                        },
                                    )),
                            ),
                    ),
                480.0,
            ))
    }

    fn apply(
        self,
        confirmation: Confirmation,
        choice: Option<CheckoutChoice>,
        finished: impl Fn(Option<String>) + Copy + 'static,
    ) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked()
            || !self.can_confirm(&confirmation.repository, &confirmation.source)
        {
            return;
        }
        self.busy.set(true);
        self.confirmation.set(None);
        self.notice
            .set(format!("{} in progress…", confirmation.operation.label()).into());
        let Confirmation {
            plan,
            repository,
            operation,
            source,
            ..
        } = confirmation;
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || match plan {
                Prepared::Checkout(plan) => {
                    let status = format!("Detached HEAD at {}", short(&source));
                    let (notice, partial) = match choice {
                        None => {
                            checkout_clean(&context, &plan)?;
                            (status, false)
                        }
                        Some(choice) => {
                            let outcome =
                                checkout_dirty(&context, &plan, choice, "GitWave commit checkout")?;
                            match outcome.stash {
                                CheckoutStash::Reapplied => {
                                    (format!("{status}. Local changes reapplied."), false)
                                }
                                CheckoutStash::Kept(error) => (
                                    format!("{status}. Local changes kept in the stash: {error}"),
                                    true,
                                ),
                                _ => (status, false),
                            }
                        }
                    };
                    Ok::<_, AppError>((source, notice, partial))
                }
                Prepared::Rewrite(plan) => rewrite_prepared(&context, &plan).map(|tip| {
                    let notice = format!("{} completed at {}", operation.label(), short(&tip));
                    (tip, notice, false)
                }),
            })
            .await;
            self.busy.set(false);
            let state = match &result {
                Ok(Ok((_, _, true))) => LogState::Partial,
                Ok(Ok(_)) => LogState::Succeeded,
                _ => LogState::Failed,
            };
            self.log.record(&repository, operation.key(), state);
            if !self.is_current_repo(&repository) {
                return;
            }
            match result {
                Ok(Ok((tip, notice, _))) => {
                    finished(Some(tip));
                    self.notice.set(notice.into());
                }
                Ok(Err(error)) => {
                    finished(None);
                    let notice = if matches!(operation, Operation::Checkout)
                        && error.code() == git::CHECKOUT_CHANGED
                    {
                        "The repository changed. Reopen Checkout Commit to review the current worktree."
                            .to_owned()
                    } else {
                        error.to_string()
                    };
                    self.notice.set(notice.into());
                }
                Err(error) => {
                    finished(None);
                    self.notice.set(error.to_string().into());
                }
            }
        });
    }

    fn can_confirm(self, target: &RepoRef, source: &str) -> bool {
        !self.show_changes.get_untracked()
            && self.is_current_repo(target)
            && self.details.with_untracked(|details| {
                details.as_ref().is_some_and(|commit| commit.sha == source)
            })
    }

    fn is_current_repo(self, target: &RepoRef) -> bool {
        self.repository.with_untracked(|repo| {
            repo.as_ref()
                .is_some_and(|repo| repo.id == target.id && repo.path == target.path)
        })
    }
}

fn short(oid: &str) -> &str {
    oid.get(..7).unwrap_or(oid)
}
