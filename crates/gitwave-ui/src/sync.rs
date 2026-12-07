use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gitwave_core::{
    application::{
        AppContext,
        branch_delete::{HistoryRemoteDeletePlan, prepare_history_remote_delete},
        desktop_services::{
            ConfirmedPush, InlineAuth, PullOptions, PushLease, PushRequest,
            references::SyncPlan as SyncDialog,
        },
        fetch, pull, push, sync_ops,
    },
    domain::{
        branch::{BranchInfo, BranchKind},
        error::{AppError, Result},
        error_codes::git::{
            FETCH_AUTH_FAILED, PUSH_AUTH_FAILED, PUSH_LEASE_STALE, SYNC_REMOTE_REQUIRED,
        },
        working_copy::WorkingCopy,
        workspace::{RepoRef, RepoStatus},
    },
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::prelude::*;

use crate::ui::checkbox;

pub(crate) use gitwave_core::application::desktop_services::references::SyncAction as Action;

#[derive(Clone, Copy)]
pub(crate) struct Sync {
    owner: Owner,
    confirmations: crate::confirmation::Confirmations,
    pub context: Signal<Option<AppContext>>,
    pub repository: Signal<Option<RepoRef>>,
    working_copy: Signal<Option<WorkingCopy>>,
    pub busy: Signal<bool>,
    pub notice: Signal<SharedString>,
    running: Signal<Option<RunningSync>>,
    options: Signal<Option<SyncDialog>>,
    options_error: Signal<Option<SharedString>>,
    draft: Signal<SyncOptions>,
    auth_prompt: Signal<Option<AuthPrompt>>,
    auth_fields: Signal<AuthFields>,
}

#[derive(Clone)]
struct RunningSync {
    repo: RepoRef,
    action: Action,
    cancel: Arc<AtomicBool>,
    timed_out: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct SyncOptions {
    remote: String,
    pull_branch: String,
    rebase: bool,
    stash: bool,
    tags: bool,
    force: bool,
}

#[derive(Clone)]
struct AuthPrompt {
    action: Action,
    repo: RepoRef,
    request: Request,
    remote: String,
    origin: String,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct AuthFields {
    pub(crate) username: String,
    pub(crate) password: String,
    pub(crate) remember: bool,
}

#[derive(Clone)]
enum Request {
    Fetch(Option<String>),
    DeleteRemote(Arc<HistoryRemoteDeletePlan>),
    Pull {
        remote: String,
        options: PullOptions,
    },
    Push {
        remote: String,
        options: Box<PushRequest>,
    },
}

fn action_label(action: Action) -> String {
    nsh_core::t!(match action {
        Action::Fetch => "status.sync.fetch",
        Action::Pull => "status.sync.pull",
        Action::Push => "status.sync.push",
        Action::DeleteRemote => "branches.deleteRemote.title",
    })
}

fn pull_branches(plan: &SyncDialog, remote: &str) -> Vec<SelectItem> {
    let prefix = format!("{remote}/");
    let preferred = plan.default_pull_branch(remote);
    let mut branches = vec![SelectItem::new(
        preferred.clone(),
        format!("{remote}/{preferred}"),
    )];
    for name in &plan.remote_branches {
        let Some(branch) = name.strip_prefix(&prefix) else {
            continue;
        };
        if branch != preferred
            && !plan.remotes.iter().any(|candidate| {
                candidate.len() > remote.len()
                    && name
                        .strip_prefix(candidate)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            })
        {
            branches.push(SelectItem::new(branch.to_owned(), name.clone()));
        }
    }
    branches
}

fn prepare_request(plan: &SyncDialog, options: SyncOptions) -> Result<Request> {
    let remote = options.remote;
    match plan.action {
        Action::Pull => Ok(Request::Pull {
            remote,
            options: PullOptions {
                branch: Some(options.pull_branch),
                expected_destination: Some(plan.branch.clone()),
                rebase: options.rebase,
                stash: options.stash,
            },
        }),
        Action::Push => {
            let destination = plan
                .destinations
                .get(&remote)
                .ok_or_else(|| {
                    AppError::protocol(
                        SYNC_REMOTE_REQUIRED,
                        "Set a remote for this branch before syncing.",
                    )
                })?
                .clone()?;
            let tags = if options.tags {
                plan.tags.clone()
            } else {
                Vec::new()
            };
            let lease = if options.force {
                plan.leases.get(&remote).cloned().transpose()?
            } else {
                None
            };
            Ok(Request::Push {
                remote,
                options: Box::new(PushRequest {
                    branch: Some(plan.branch.clone()),
                    tags: options.tags,
                    force: options.force,
                    confirmed: Some(ConfirmedPush {
                        tip: plan.tip.clone(),
                        tags,
                    }),
                    destination: Some(destination),
                    lease,
                }),
            })
        }
        Action::Fetch | Action::DeleteRemote => unreachable!(),
    }
}

impl Request {
    fn force_confirmation(&self) -> Option<String> {
        let Self::Push { remote, options } = self else {
            return None;
        };
        options.force.then(|| {
            let lease_note = match options.lease.and_then(PushLease::short_sha) {
                Some(sha) => nsh_core::t!("commits.sync.forcePushLeaseMatch", sha = sha),
                None => nsh_core::t!("commits.sync.forcePushLeaseAbsent"),
            };
            format!(
                "{remote}/{}\n{}\n{lease_note}",
                options.branch.as_deref().unwrap_or_default(),
                nsh_core::t!("commits.sync.forcePushWarning"),
            )
        })
    }

    fn run(
        self,
        context: &AppContext,
        selected: &RepoRef,
        flag: Arc<AtomicBool>,
        auth: Option<InlineAuth>,
    ) -> Result<Vec<String>> {
        let ws = &selected.workspace_id;
        let repo = Some(selected.id.as_str());
        let _guard = sync_ops::register(ws, &flag);
        match self {
            Self::DeleteRemote(plan) => plan
                .execute(context, Some(flag), auth.as_ref())
                .map(|()| Vec::new()),
            Self::Fetch(remote) => fetch(
                context,
                ws,
                repo,
                remote,
                None,
                Some(flag),
                auth,
                "nsh-fetch",
            )
            .map(|()| Vec::new()),
            Self::Pull { remote, options } => pull(
                context,
                ws,
                repo,
                Some(remote),
                options,
                None,
                Some(flag),
                auth,
                "nsh-pull",
            )
            .map(|()| Vec::new()),
            Self::Push { remote, options } => push(
                context,
                ws,
                repo,
                Some(remote),
                *options,
                None,
                Some(flag),
                auth,
                "nsh-push",
            )
            .map(|outcome| outcome.skipped_tags),
        }
    }

    fn set_auth_remote(&mut self, challenged: &str) -> bool {
        match self {
            Self::DeleteRemote(plan) => plan.remote() == challenged,
            Self::Fetch(remote) if remote.is_none() => {
                *remote = Some(challenged.to_owned());
                true
            }
            Self::Fetch(Some(remote)) | Self::Pull { remote, .. } | Self::Push { remote, .. } => {
                remote == challenged
            }
            Self::Fetch(None) => false,
        }
    }
}

impl Sync {
    pub fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
        confirmations: crate::confirmation::Confirmations,
        working_copy: Signal<Option<WorkingCopy>>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            confirmations,
            context,
            repository,
            working_copy,
            busy,
            notice,
            running: signal_with(None, SignalEquals::Never),
            options: signal_with(None, SignalEquals::Never),
            options_error: signal(None),
            draft: signal(SyncOptions::default()),
            auth_prompt: signal_with(None, SignalEquals::Never),
            auth_fields: signal(AuthFields::default()),
        };
        effect(move || {
            let _ = repository.get();
            state.options.set(None);
            state.close_auth();
        });
        state
    }

    pub fn controls(
        self,
        on_change: impl Fn() + Clone + 'static,
        compact: impl Fn() -> bool + Copy + 'static,
    ) -> impl IntoElement {
        use crate::chrome::{glyph, icon, tooltip_label};
        let mut controls = view().flex_row().gap_2();
        for (action, symbol) in [
            (Action::Fetch, glyph::FETCH),
            (Action::Pull, glyph::ARROW_DOWN),
            (Action::Push, glyph::ARROW_UP),
        ] {
            let update = on_change.clone();
            controls = controls.child(
                nsh_base::button()
                    .app_class(crate::ui::glass_class(
                        "cursor-pointer disabled:cursor-default h-7 flex-row items-center gap-1.5 rounded-md border border-workbench-divider bg-workbench-panel px-2 text-[12px] font-medium hover:bg-accent focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px] disabled:opacity-40",
                        "cursor-pointer disabled:cursor-default h-7 flex-row items-center gap-1.5 rounded-md border border-workbench-glass-border bg-workbench-glass-control px-2 text-[12px] font-medium hover:bg-workbench-glass-control-hover focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px] disabled:opacity-40",
                    ))
                    .w(move || {
                        px(match (compact(), action == Action::Fetch) {
                            (true, true) => 28.0,
                            (true, false) => 48.0,
                            (false, true) => 82.0,
                            (false, false) => 94.0,
                        })
                    })
                    .style_when(compact, |style| style.px_1())
                    .justify_center()
                    .disabled(move || !self.can_start(action))
                    .child(icon(symbol, 14.0).app_class("text-workbench-ink"))
                    .child(when(move || !compact(), move || text(move || action_label(action))))
                    .accessibility_label(move || Some(action_label(action).into()))
                    .tooltip(tooltip_label(move || action_label(action)))
                    .child(dynamic(move || {
                        self.count(action).filter(|count| *count > 0).map(|count| {
                            text(count.to_string())
                                .app_class("rounded-full bg-workbench-badge px-1.5 text-[10px] font-semibold text-workbench-ink")
                        })
                    }))
                    .on_press(move || {
                        if action == Action::Fetch {
                            let _ = self.fetch_selected(update.clone());
                        } else {
                            self.configure(action);
                        }
                    }),
            );
        }
        let after_auth = on_change.clone();
        controls
            .child(dynamic(move || {
                self.options
                    .get()
                    .map(|options| self.options_dialog(options, on_change.clone()))
            }))
            .child(dynamic(move || {
                self.auth_prompt
                    .get()
                    .map(|prompt| self.auth_dialog(prompt, after_auth.clone()))
            }))
    }

    pub(crate) fn progress_controls(self) -> impl IntoElement {
        dynamic(move || {
            self.running.get().map(|running| {
                let action = running.action;
                let cancellable = !running.timed_out && !running.cancel.load(Ordering::Acquire);
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        nsh_base::progress()
                            .indeterminate(true)
                            .accessibility_label(move || {
                                Some(
                                    nsh_core::t!(
                                        "status.sync.running",
                                        operation = action_label(action)
                                    )
                                    .into(),
                                )
                            })
                            .track_class("h-1 w-14 rounded-full bg-accent")
                            .indicator_class("h-1 w-1/2 animate-pulse rounded-full bg-primary"),
                    )
                    .child(cancellable.then(|| {
                        crate::chrome::workbench_title_action()
                            .child(text(|| nsh_core::t!("common.cancel")))
                            .on_press(move || {
                                if let Some(running) = self.running.get_untracked()
                                    && !running.timed_out
                                    && !running.cancel.swap(true, Ordering::AcqRel)
                                {
                                    self.running.set(Some(running));
                                    self.notice
                                        .set(nsh_core::t!("status.sync.cancelling").into());
                                }
                            })
                    }))
            })
        })
    }

    fn can_start(self, action: Action) -> bool {
        !self.busy.get()
            && self.repository.with(|repo| {
                repo.as_ref().is_some_and(|repo| {
                    repo.status == RepoStatus::Active
                        && (action == Action::Fetch
                            || self.working_copy.with(|copy| {
                                copy.as_ref().is_some_and(|copy| {
                                    copy.repo_id == repo.id
                                        && copy.branch != "(detached)"
                                        && !copy.sha.is_empty()
                                })
                            }))
                })
            })
    }

    fn count(self, action: Action) -> Option<u32> {
        if action == Action::Fetch {
            return None;
        }
        self.repository.with(|repo| {
            self.working_copy.with(|copy| {
                let copy = copy.as_ref().filter(|copy| {
                    repo.as_ref().is_some_and(|repo| repo.id == copy.repo_id)
                        && copy.branch != "(detached)"
                })?;
                Some(if action == Action::Pull {
                    copy.behind
                } else {
                    copy.ahead
                })
            })
        })
    }

    pub(crate) fn configure(self, action: Action) {
        if matches!(action, Action::Pull | Action::Push) && self.can_start(action) {
            self.configure_source(action, None);
        }
    }

    pub(crate) fn push_branch(self, branch: BranchInfo) {
        if branch.kind == BranchKind::Local {
            self.configure_source(Action::Push, Some(branch));
        }
    }

    fn configure_source(self, action: Action, source: Option<BranchInfo>) {
        let Some((repo, context)) = self
            .repository
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked()
            || self.options.with_untracked(Option::is_some)
            || self.auth_prompt.with_untracked(Option::is_some)
        {
            return;
        }
        self.busy.set(true);
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let options =
                blocking(move || SyncDialog::load(&context, target, action, source)).await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match options {
                Ok(Ok(Some(settings))) => {
                    let remote = settings.selected_remote.clone();
                    self.draft.set(SyncOptions {
                        pull_branch: settings.default_pull_branch(&remote),
                        remote,
                        ..SyncOptions::default()
                    });
                    self.options_error.set(None);
                    self.options.set(Some(settings));
                }
                Ok(Ok(None)) => self.notice.set(nsh_core::t!("remotes.empty").into()),
                Ok(Err(error)) => self.notice.set(crate::locale::error_message(&error).into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    pub(crate) fn refresh_selected(self, on_change: impl Fn() + 'static) -> bool {
        self.fetch_selected(on_change)
    }

    pub(crate) fn fetch_selected(self, on_change: impl Fn() + 'static) -> bool {
        self.fetch(None, on_change)
    }

    pub(crate) fn fetch_remote(self, name: String, on_change: impl Fn() + 'static) -> bool {
        self.fetch(Some(name), on_change)
    }

    fn fetch(self, remote: Option<String>, on_change: impl Fn() + 'static) -> bool {
        self.fetch_with(remote, std::rc::Rc::new(on_change))
    }

    fn fetch_with(self, remote: Option<String>, on_change: std::rc::Rc<dyn Fn()>) -> bool {
        let Some((context, repo)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
        else {
            return false;
        };
        if repo.status != RepoStatus::Active
            || self.busy.get_untracked()
            || self.options.with_untracked(Option::is_some)
            || self.auth_prompt.with_untracked(Option::is_some)
        {
            return false;
        }
        self.busy.set(true);
        crate::ui::spawn_for(
            self.owner,
            self.execute_erased(
                context,
                repo,
                Action::Fetch,
                Request::Fetch(remote),
                None,
                on_change,
            ),
        );
        true
    }

    pub(crate) fn delete_remote(self, branch: BranchInfo, on_change: impl Fn() + 'static) {
        let Some((context, repo)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked()
            || self.options.with_untracked(Option::is_some)
            || self.auth_prompt.with_untracked(Option::is_some)
        {
            return;
        }
        let name = branch.name;
        let base = branch.last_commit_sha;
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let prepare_context = context.clone();
            let target = repo.clone();
            let displayed = name.clone();
            let prepared = blocking(move || {
                prepare_history_remote_delete(
                    &prepare_context,
                    &target.workspace_id,
                    &target.id,
                    &displayed,
                    &base,
                )
            })
            .await;
            if !self.is_current(&repo) {
                self.busy.set(false);
                return;
            }
            let plan = match prepared {
                Ok(Ok(plan)) => plan,
                Ok(Err(error)) => {
                    self.busy.set(false);
                    self.notice.set(crate::locale::error_message(&error).into());
                    return;
                }
                Err(error) => {
                    self.busy.set(false);
                    self.notice.set(error.to_string().into());
                    return;
                }
            };
            let action = Action::DeleteRemote;
            let answer = self
                .confirmations
                .alert()
                .title(action_label(action))
                .description(nsh_core::t!(
                    "branches.deleteRemote.description",
                    name = name
                ))
                .cancel("cancel", nsh_core::t!("common.cancel"))
                .destructive("delete", action_label(action))
                .show()
                .await;
            if self.is_current(&repo) && answer.is_ok_and(|answer| answer.action == Some("delete"))
            {
                self.execute(
                    context,
                    repo,
                    action,
                    Request::DeleteRemote(Arc::new(plan)),
                    None,
                    on_change,
                )
                .await;
            } else {
                self.busy.set(false);
            }
        });
    }

    fn options_dialog(
        self,
        settings: SyncDialog,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        use crate::ui;
        use nsh_core::t;

        let action = settings.action;
        let close = move || self.options.set(None);
        let choice = settings.clone();
        let remote = ui::dialog_select(
            || t!("commits.sync.remote"),
            move || Some(self.draft.with(|draft| draft.remote.clone().into())),
        )
        .items(
            settings
                .remotes
                .iter()
                .map(|remote| SelectItem::new(remote.clone(), remote.clone()))
                .collect::<Vec<_>>(),
        )
        .value(move || {
            SelectValue::from(Some(
                self.draft
                    .with(|draft| SharedString::from(draft.remote.clone())),
            ))
        })
        .on_change(move |value: &Option<SharedString>| {
            if let Some(remote) = value
                .as_ref()
                .filter(|name| choice.remotes.iter().any(|remote| remote == name.as_ref()))
            {
                self.options_error.set(None);
                self.draft.update(|draft| {
                    draft.remote = remote.to_string();
                    draft.pull_branch = choice.default_pull_branch(remote);
                });
            }
        });
        let group = || view().gap_2().p_3().app_class("rounded-[12px] bg-muted");
        let field = |label, content: AnyElement| {
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(move || t!(label))
                        .w(px(64.0))
                        .flex_none()
                        .app_class("text-muted-foreground"),
                )
                .child(view().flex_1().min_w(px(0.0)).child(content))
        };
        let fields = group()
            .text_size(px(13.25))
            .child(field("commits.sync.remote", remote.into_element()));
        let (fields, options) = if action == Action::Pull {
            let branches = settings.clone();
            let branch = ui::dialog_select(
                || t!("commits.sync.branch"),
                move || {
                    Some(
                        self.draft
                            .with(|draft| format!("{}/{}", draft.remote, draft.pull_branch).into()),
                    )
                },
            )
            .items(move || {
                self.draft
                    .with(|draft| pull_branches(&branches, &draft.remote))
            })
            .value(move || {
                SelectValue::from(Some(
                    self.draft
                        .with(|draft| SharedString::from(draft.pull_branch.clone())),
                ))
            })
            .on_change(move |value: &Option<SharedString>| {
                if let Some(branch) = value {
                    self.draft
                        .update(|draft| draft.pull_branch = branch.to_string());
                }
            });
            (
                fields
                    .child(field("commits.sync.branch", branch.into_element()))
                    .child(field(
                        "commits.sync.into",
                        text(settings.branch.clone())
                            .h(px(20.0))
                            .truncate()
                            .into_element(),
                    )),
                group()
                    .child(checkbox(
                        || t!("commits.sync.rebaseInstead"),
                        move || self.draft.with(|draft| draft.rebase),
                        move |checked| self.draft.update(|draft| draft.rebase = checked),
                    ))
                    .child(checkbox(
                        || t!("commits.sync.stashAndReapply"),
                        move || self.draft.with(|draft| draft.stash),
                        move |checked| self.draft.update(|draft| draft.stash = checked),
                    )),
            )
        } else {
            let branch = settings.branch.clone();
            let tag_names = settings
                .tags
                .iter()
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let has_tags = !tag_names.is_empty();
            (
                fields
                    .child(field(
                        "commits.sync.branch",
                        text(settings.branch.clone())
                            .h(px(20.0))
                            .truncate()
                            .into_element(),
                    ))
                    .child(field(
                        "commits.sync.to",
                        text(move || {
                            self.draft
                                .with(|draft| format!("{}/{branch}", draft.remote))
                        })
                        .h(px(20.0))
                        .truncate()
                        .into_element(),
                    )),
                group()
                    .child(
                        checkbox(
                            move || {
                                if has_tags {
                                    t!("commits.sync.pushCommitTagsWithTip", tag = &tag_names)
                                } else {
                                    t!("commits.sync.pushCommitTags")
                                }
                            },
                            move || self.draft.with(|draft| draft.tags),
                            move |checked| self.draft.update(|draft| draft.tags = checked),
                        )
                        .disabled(!has_tags)
                        .style_when(!has_tags, |style| style.opacity(0.45)),
                    )
                    .child(checkbox(
                        || t!("commits.sync.forcePush"),
                        move || self.draft.with(|draft| draft.force),
                        move |checked| self.draft.update(|draft| draft.force = checked),
                    )),
            )
        };
        ui::dialog()
            .label(move || action_label(action))
            .on_cancel(close)
            .child(ui::dialog_body_with_backdrop(
                view()
                    .gap_3()
                    .p_4()
                    .child(ui::dialog_heading(move || action_label(action), close))
                    .child(ui::dialog_description(move || {
                        if action == Action::Pull {
                            t!("commits.sync.pullDescription")
                        } else {
                            t!("commits.sync.pushDescription")
                        }
                    }))
                    .child(fields)
                    .child(options)
                    .child(dynamic(move || {
                        self.options_error.get().map(ui::dialog_error)
                    }))
                    .child(
                        ui::dialog_form_actions(
                            ui::dialog_cancel().w(relative(0.31)).on_press(close),
                            ui::dialog_primary()
                                .child(text(move || action_label(action)))
                                .on_press(move || self.start(on_change.clone())),
                        )
                        .mt_3(),
                    ),
                480.0,
                true,
                close,
            ))
    }

    fn start(self, on_change: impl Fn() + 'static) {
        let Some((settings, context)) = self
            .options
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        let repo = settings.repo.clone();
        let action = settings.action;
        if self.busy.get_untracked() || !self.is_current(&repo) {
            return;
        }
        let request = match prepare_request(&settings, self.draft.get_untracked()) {
            Ok(request) => request,
            Err(error) => {
                self.options_error
                    .set(Some(crate::locale::error_message(&error).into()));
                return;
            }
        };
        self.options.set(None);
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            if let Some(description) = request.force_confirmation() {
                let answer = self
                    .confirmations
                    .alert()
                    .title(action_label(action))
                    .description(description)
                    .cancel("cancel", nsh_core::t!("common.cancel"))
                    .destructive("confirm", nsh_core::t!("commits.sync.forcePush"))
                    .show()
                    .await;
                match answer {
                    Ok(answer) if answer.action == Some("confirm") => {}
                    Ok(_) => {
                        self.busy.set(false);
                        return;
                    }
                    Err(error) => {
                        self.busy.set(false);
                        self.notice.set(error.to_string().into());
                        return;
                    }
                }
            }
            if !self.is_current(&repo) {
                self.busy.set(false);
                return;
            }
            self.execute(context, repo, action, request, None, on_change)
                .await;
        });
    }

    fn close_auth(self) {
        self.auth_prompt.set(None);
        self.auth_fields.set(AuthFields::default());
    }

    fn auth_dialog(
        self,
        prompt: AuthPrompt,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        auth_dialog_view(
            prompt.remote,
            prompt.origin,
            self.auth_fields,
            move || self.close_auth(),
            move || self.retry_auth(on_change.clone()),
        )
    }

    fn retry_auth(self, on_change: impl Fn() + 'static) {
        let Some((prompt, context)) = self
            .auth_prompt
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        let fields = self.auth_fields.get_untracked();
        let username = fields.username.trim();
        if self.busy.get_untracked()
            || !self.is_current(&prompt.repo)
            || username.is_empty()
            || fields.password.is_empty()
        {
            return;
        }
        let auth = InlineAuth::new(username.to_owned(), fields.password, fields.remember)
            .for_remote_origin(prompt.origin);
        self.close_auth();
        self.busy.set(true);
        crate::ui::spawn_for(
            self.owner,
            self.execute(
                context,
                prompt.repo,
                prompt.action,
                prompt.request,
                Some(auth),
                on_change,
            ),
        );
    }

    async fn execute(
        self,
        context: AppContext,
        repo: RepoRef,
        action: Action,
        request: Request,
        auth: Option<InlineAuth>,
        on_change: impl Fn() + 'static,
    ) {
        self.execute_erased(
            context,
            repo,
            action,
            request,
            auth,
            std::rc::Rc::new(on_change),
        )
        .await;
    }

    async fn execute_erased(
        self,
        context: AppContext,
        repo: RepoRef,
        action: Action,
        request: Request,
        auth: Option<InlineAuth>,
        on_change: std::rc::Rc<dyn Fn()>,
    ) {
        self.notice
            .set(nsh_core::t!("status.sync.running", operation = action_label(action)).into());
        let flag = Arc::new(AtomicBool::new(false));
        self.running.set(Some(RunningSync {
            repo: repo.clone(),
            action,
            cancel: flag.clone(),
            timed_out: false,
        }));
        self.set_timeout(flag.clone(), action);
        let target = repo.clone();
        let operation_flag = flag.clone();
        let retry = auth.is_none().then(|| request.clone());
        let push_destination = match &request {
            Request::Push { remote, .. } => remote.clone(),
            _ => String::new(),
        };
        let outcome = blocking(move || request.run(&context, &target, operation_flag, auth)).await;
        let timed_out = self
            .running
            .with_untracked(|running| running.as_ref().is_some_and(|running| running.timed_out));
        self.running.set(None);
        self.busy.set(false);
        if !self.is_current(&repo) {
            return;
        }
        if !timed_out {
            let mut stale_lease_prompt = None;
            let message = match outcome {
                Ok(Ok(skipped)) if !skipped.is_empty() => {
                    nsh_core::t!(
                        "status.sync.pushedSkipped",
                        remote = push_destination,
                        tags = skipped.join(", ")
                    )
                }
                Ok(Ok(_)) => {
                    nsh_core::t!("status.sync.completed", operation = action_label(action))
                }
                Ok(Err(error)) => {
                    if !flag.load(Ordering::Acquire)
                        && let Some(mut request) = retry
                        && let Some((remote, origin)) = auth_challenge(&error)
                        && request.set_auth_remote(&remote)
                    {
                        self.auth_prompt.set(Some(AuthPrompt {
                            action,
                            repo: repo.clone(),
                            request,
                            remote,
                            origin,
                        }));
                    }
                    let message = crate::locale::error_message(&error);
                    if !flag.load(Ordering::Acquire)
                        && error.code() == PUSH_LEASE_STALE
                        && !push_destination.is_empty()
                    {
                        stale_lease_prompt = Some((push_destination.clone(), message.clone()));
                    }
                    message
                }
                Err(error) => error.to_string(),
            };
            self.notice.set(message.into());
            if let Some((stale_remote, stale_message)) = stale_lease_prompt {
                let stale_repo = repo.clone();
                let stale_on_change = on_change.clone();
                crate::ui::spawn_for(self.owner, async move {
                    let answer = self
                        .confirmations
                        .alert()
                        .title(action_label(action))
                        .description(stale_message)
                        .cancel("cancel", nsh_core::t!("common.cancel"))
                        .action("fetch", nsh_core::t!("commits.sync.fetchAndReview"))
                        .show()
                        .await;
                    if self.is_current(&stale_repo)
                        && answer.is_ok_and(|answer| answer.action == Some("fetch"))
                    {
                        let _ = self.fetch_with(Some(stale_remote), stale_on_change);
                    }
                });
            }
            on_change();
            return;
        }
        on_change();
    }

    fn set_timeout(self, flag: Arc<AtomicBool>, action: Action) {
        crate::ui::spawn_for(self.owner, async move {
            timer(sync_ops::SYNC_OP_TIMEOUT).await;
            let Some(mut running) = self
                .running
                .get_untracked()
                .filter(|running| Arc::ptr_eq(&running.cancel, &flag))
            else {
                return;
            };
            if self.is_current(&running.repo) {
                let message =
                    crate::locale::error_message(&sync_ops::timeout_error(&action_label(action)));
                self.notice
                    .set(nsh_core::t!("status.sync.timeoutWaiting", message = message).into());
            }
            running.timed_out = true;
            self.running.set(Some(running));
            // The transport may still be writing. Keep the write gate until it exits.
            flag.store(true, Ordering::Release);
        });
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.repository
            .with_untracked(|repo| repo.as_ref().is_some_and(|repo| same_repo(repo, target)))
    }
}

fn same_repo(left: &RepoRef, right: &RepoRef) -> bool {
    left.id == right.id && left.workspace_id == right.workspace_id && left.path == right.path
}

pub(crate) fn auth_challenge(error: &AppError) -> Option<(String, String)> {
    let AppError::Credential {
        code:
            gitwave_core::domain::error_codes::git::CLONE_AUTH_FAILED
            | FETCH_AUTH_FAILED
            | PUSH_AUTH_FAILED,
        params,
        ..
    } = error
    else {
        return None;
    };
    let param = |name| {
        params
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    };
    Some((param("remote")?, param("credential_origin")?))
}

pub(crate) fn auth_dialog_view(
    remote: String,
    origin: String,
    auth_fields: Signal<AuthFields>,
    close: impl Fn() + Clone + 'static,
    submit: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    use crate::ui;
    use nsh_core::t;

    let close_dialog = close.clone();
    let close_heading = close.clone();
    let close_cancel = close.clone();
    let close_backdrop = close;
    let composing = signal(false);
    let on_composition = move |event: &Composition| composing.set(event.composing);
    let on_key = move |key: &str| {
        if key == "Escape" && !composing.get_untracked() {
            close_dialog();
        }
    };
    let field = || {
        ui::dialog_input()
            .h(px(34.0))
            .min_h(px(34.0))
            .px(px(12.0))
            .text_size(px(14.0))
    };
    ui::dialog()
        .label(|| t!("common.authPrompt.title"))
        .on_cancel(close_backdrop.clone())
        .child(ui::dialog_body_with_backdrop(
            view()
                .gap_3()
                .p_4()
                .child(ui::dialog_heading(
                    || t!("common.authPrompt.title"),
                    close_heading,
                ))
                .child(
                    view()
                        .gap_1()
                        .child(ui::dialog_description(move || {
                            t!("common.authPrompt.description", remote = remote)
                        }))
                        .child(ui::dialog_label(origin)),
                )
                .child(
                    view()
                        .gap_2()
                        .p_3()
                        .app_class("rounded-[12px] bg-muted")
                        .child(
                            field()
                                .label(|| t!("common.authPrompt.username"))
                                .placeholder(|| t!("common.authPrompt.username"))
                                .auto_focus(true)
                                .value(move || auth_fields.with(|fields| fields.username.clone()))
                                .on_composition_change(on_composition)
                                .on_key_press(on_key.clone())
                                .on_change(move |value: &str| {
                                    auth_fields.update(|fields| fields.username = value.to_owned())
                                }),
                        )
                        .child(
                            field()
                                .label(|| t!("common.authPrompt.token"))
                                .placeholder(|| t!("common.authPrompt.token"))
                                .masked(true)
                                .value(move || auth_fields.with(|fields| fields.password.clone()))
                                .on_composition_change(on_composition)
                                .on_key_press(on_key.clone())
                                .on_change(move |value: &str| {
                                    auth_fields.update(|fields| fields.password = value.to_owned())
                                }),
                        )
                        .child(checkbox(
                            || t!("repo.setup.rememberCredentials"),
                            move || auth_fields.with(|fields| fields.remember),
                            move |checked| auth_fields.update(|fields| fields.remember = checked),
                        )),
                )
                .child(
                    ui::dialog_form_actions(
                        ui::dialog_cancel().w(relative(0.31)).on_press(close_cancel),
                        ui::dialog_primary()
                            .child(text(move || {
                                if auth_fields.with(|fields| fields.remember) {
                                    t!("common.authPrompt.submit")
                                } else {
                                    t!("common.retry")
                                }
                            }))
                            .disabled(move || {
                                auth_fields.with(|fields| {
                                    fields.username.trim().is_empty() || fields.password.is_empty()
                                })
                            })
                            .on_press(submit),
                    )
                    .mt_3(),
                ),
            480.0,
            false,
            close_backdrop,
        ))
}
