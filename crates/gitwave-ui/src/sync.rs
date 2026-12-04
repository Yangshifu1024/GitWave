use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gitwave_core::{
    application::{
        AppContext,
        branch_delete::{HistoryRemoteDeletePlan, prepare_history_remote_delete},
        fetch, pull, push, sync_ops,
    },
    domain::{
        branch::{BranchInfo, BranchKind},
        error::{AppError, Result},
        error_codes::git::{FETCH_AUTH_FAILED, PUSH_AUTH_FAILED},
        workspace::RepoRef,
    },
    infrastructure::git::{
        credentials::InlineAuth,
        remote::{
            ConfirmedPush, PullOptions, PushRequest, list_remotes, prepare_branch_push_destination,
            push_tip_tags,
        },
    },
};
use nsh_base::{SelectItem, SelectValue, button};
use nsh_core::prelude::*;

use crate::{
    operation_log::{OperationLog, State as LogState},
    ui::checkbox,
};

#[derive(Clone, Copy)]
pub(crate) struct Sync {
    owner: Owner,
    confirmations: crate::confirmation::Confirmations,
    pub context: Signal<Option<AppContext>>,
    pub repository: Signal<Option<RepoRef>>,
    pub busy: Signal<bool>,
    pub notice: Signal<SharedString>,
    log: OperationLog,
    running: Signal<Option<RunningSync>>,
    options: Signal<Option<SyncDialog>>,
    draft: Signal<SyncOptions>,
    auth_prompt: Signal<Option<AuthPrompt>>,
    auth_fields: Signal<AuthFields>,
}

#[derive(Clone)]
struct RunningSync {
    repo: RepoRef,
    cancel: Arc<AtomicBool>,
    timed_out: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Fetch,
    Pull,
    Push,
    DeleteRemote,
}

impl Action {
    fn key(self) -> &'static str {
        match self {
            Self::Fetch => "status.sync.fetch",
            Self::Pull => "status.sync.pull",
            Self::Push => "status.sync.push",
            Self::DeleteRemote => "branches.deleteRemote.title",
        }
    }

    fn label(self) -> String {
        nsh_core::t!(self.key())
    }
}

#[derive(Clone, PartialEq, Eq)]
struct SyncDialog {
    action: Action,
    repo: RepoRef,
    remotes: Vec<String>,
    source: Option<BranchInfo>,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct SyncOptions {
    remote: Option<String>,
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
struct AuthFields {
    username: String,
    password: String,
    remember: bool,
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

impl Request {
    fn prepare(
        context: &AppContext,
        selected: &RepoRef,
        action: Action,
        options: SyncOptions,
        source: Option<BranchInfo>,
    ) -> Result<Self> {
        if matches!(action, Action::Fetch) {
            return Ok(Self::Fetch(options.remote));
        }
        let repo = context.open_repo(&selected.path)?;
        let (branch, push_tip) = if let Some(source) = source {
            (source.name, Some(source.last_commit_sha))
        } else {
            let head = repo.head()?;
            if !head.is_branch() {
                return Err(AppError::protocol(
                    "git.sync.branch_required",
                    "Check out a local branch first.",
                ));
            }
            let tip = (action == Action::Push)
                .then(|| head.peel_to_commit().map(|tip| tip.id().to_string()))
                .transpose()?;
            (head.shorthand()?.to_owned(), tip)
        };
        let configuration = repo.config()?;
        let configured = configuration
            .get_string(&format!("branch.{branch}.remote"))
            .ok();
        let remotes = list_remotes(&repo)?;
        let push_remote = matches!(action, Action::Push)
            .then(|| {
                configuration
                    .get_string(&format!("branch.{branch}.pushRemote"))
                    .or_else(|_| configuration.get_string("remote.pushDefault"))
                    .ok()
            })
            .flatten();
        let explicitly_configured = push_remote.or_else(|| configured.clone());
        let remote = options
            .remote
            .or(explicitly_configured)
            .or_else(|| {
                remotes
                    .iter()
                    .find(|name| name.as_str() == "origin")
                    .cloned()
            })
            .or_else(|| (remotes.len() == 1).then(|| remotes[0].clone()))
            .filter(|name| remotes.contains(name))
            .ok_or_else(|| {
                AppError::protocol(
                    "git.sync.remote_required",
                    "Set a remote for this branch before syncing.",
                )
            })?;
        match action {
            Action::Fetch | Action::DeleteRemote => unreachable!(),
            Action::Pull => {
                let requested = options.pull_branch.trim();
                let source = if requested.is_empty() {
                    configuration
                        .get_string(&format!("branch.{branch}.merge"))
                        .ok()
                        .and_then(|reference| {
                            reference.strip_prefix("refs/heads/").map(str::to_owned)
                        })
                        .filter(|_| configured.as_deref() == Some(&remote))
                        .unwrap_or_else(|| branch.clone())
                } else {
                    requested.to_owned()
                };
                Ok(Self::Pull {
                    remote,
                    options: PullOptions {
                        branch: Some(source),
                        expected_destination: Some(branch),
                        rebase: options.rebase,
                        stash: options.stash,
                    },
                })
            }
            Action::Push => {
                let tip = push_tip.expect("push has a source tip");
                let destination = prepare_branch_push_destination(&repo, &remote, &branch, &tip)?;
                let tags = if options.tags {
                    push_tip_tags(&repo, &tip)?
                } else {
                    Vec::new()
                };
                Ok(Self::Push {
                    remote,
                    options: Box::new(PushRequest {
                        branch: Some(branch),
                        tags: options.tags,
                        force: options.force,
                        confirmed: Some(ConfirmedPush { tip, tags }),
                        destination: Some(destination),
                    }),
                })
            }
        }
    }

    fn confirm(&self) -> Option<String> {
        match self {
            Self::Fetch(_) | Self::DeleteRemote(_) => None,
            Self::Pull { remote, options } => Some(format!(
                "{} {} from {remote}/{}.{}",
                if options.rebase {
                    "Rebase"
                } else {
                    "Fast-forward"
                },
                options.expected_destination.as_deref().unwrap_or_default(),
                options.branch.as_deref().unwrap_or_default(),
                if options.stash {
                    " Local changes will be stashed and reapplied."
                } else {
                    ""
                },
            )),
            Self::Push { remote, options } => {
                let branch = options.branch.as_deref().unwrap_or_default();
                let tags = options
                    .confirmed
                    .iter()
                    .flat_map(|confirmed| &confirmed.tags)
                    .map(|tag| tag.name.as_str())
                    .collect::<Vec<_>>();
                let mut description = format!("Push {branch} to {remote}/{branch}.");
                if !tags.is_empty() {
                    description.push_str(&format!(" Include tags: {}.", tags.join(", ")));
                }
                if options.force {
                    description.push(' ');
                    description.push_str(&nsh_core::t!("commits.sync.forcePushWarning"));
                }
                Some(description)
            }
        }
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
        log: OperationLog,
        confirmations: crate::confirmation::Confirmations,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            confirmations,
            context,
            repository,
            busy,
            notice,
            log,
            running: signal_with(None, SignalEquals::Never),
            options: signal(None),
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

    pub fn controls(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        use crate::chrome::{glyph, icon, title_action};
        let mut controls = view()
            .flex_row()
            .border_1()
            .border_color(move || nsh_base::theme().border)
            .rounded(px(6.0));
        let after_auth = on_change.clone();
        for (action, symbol) in [
            (Action::Fetch, glyph::FETCH),
            (Action::Pull, glyph::ARROW_DOWN),
            (Action::Push, glyph::ARROW_UP),
        ] {
            controls = controls.child(
                title_action()
                    .w(px(76.0))
                    .justify_center()
                    .disabled(move || self.busy.get() || self.repository.with(Option::is_none))
                    .child(icon(symbol, 14.0))
                    .child(text(move || action.label()))
                    .on_press(move || self.configure(action)),
            );
        }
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
            .child(dynamic(move || {
                let selected = self.repository.get();
                self.running
                    .with(|running| {
                        running.as_ref().is_some_and(|running| {
                            !running.timed_out
                                && selected
                                    .as_ref()
                                    .is_some_and(|repo| same_repo(repo, &running.repo))
                        })
                    })
                    .then(|| {
                        button()
                            .child(text(|| nsh_core::t!("common.cancel")))
                            .on_press(move || {
                                if let Some(running) = self.running.get_untracked()
                                    && self.is_current(&running.repo)
                                {
                                    running.cancel.store(true, Ordering::Release);
                                    self.notice
                                        .set(nsh_core::t!("status.sync.cancelling").into());
                                }
                            })
                    })
            }))
    }

    pub(crate) fn configure(self, action: Action) {
        self.configure_source(action, None);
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
        let path = repo.path.clone();
        crate::ui::spawn_for(self.owner, async move {
            let remotes = blocking(move || list_remotes(&context.open_repo(&path)?)).await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match remotes {
                Ok(Ok(remotes)) if !remotes.is_empty() => {
                    self.draft.set(SyncOptions::default());
                    self.options.set(Some(SyncDialog {
                        action,
                        repo,
                        remotes,
                        source,
                    }));
                }
                Ok(Ok(_)) => self.notice.set(nsh_core::t!("remotes.empty").into()),
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    pub(crate) fn refresh_selected(self, on_change: impl Fn() + 'static) {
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
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            self.execute(
                context,
                repo,
                Action::Fetch,
                Request::Fetch(None),
                None,
                on_change,
            )
            .await;
        });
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
                    self.notice.set(error.to_string().into());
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
                .title(action.label())
                .description(nsh_core::t!(
                    "branches.deleteRemote.description",
                    name = name
                ))
                .cancel("cancel", nsh_core::t!("common.cancel"))
                .destructive("delete", action.label())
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
        let automatic = move || match action {
            Action::Fetch => t!("commits.sync.allRemotes"),
            _ => t!("commits.sync.branchConfiguration"),
        };
        let remotes = settings.remotes;
        let remote = ui::dialog_select(automatic, move || {
            self.draft
                .with(|draft| draft.remote.clone().map(Into::into))
        })
        .accessibility_label(|| Some(t!("commits.sync.remote").into()))
        .items(move || {
            std::iter::once(SelectItem::new("", automatic()))
                .chain(
                    remotes
                        .iter()
                        .map(|name| SelectItem::new(name.clone(), name.clone())),
                )
                .collect::<Vec<_>>()
        })
        .value(move || {
            SelectValue::from(Some(SharedString::from(
                self.draft
                    .with(|draft| draft.remote.clone().unwrap_or_default()),
            )))
        })
        .on_change(move |value: &Option<SharedString>| {
            self.draft.update(|options| {
                options.remote = value
                    .as_ref()
                    .filter(|remote| !remote.is_empty())
                    .map(ToString::to_string);
            });
        });
        let group = || {
            view()
                .gap_2()
                .p_3()
                .app_class("rounded-[10px] bg-background")
        };
        let mut fields =
            group()
                .child(settings.source.map(|branch| {
                    ui::dialog_field(|| t!("commits.sync.branch"), text(branch.name))
                }))
                .child(ui::dialog_field(|| t!("commits.sync.remote"), remote));
        let options = match action {
            Action::Pull => {
                fields = fields.child(ui::dialog_field(
                    || t!("commits.sync.branch"),
                    ui::dialog_input()
                        .label(|| t!("commits.sync.branch"))
                        .placeholder(|| t!("repo.setup.upstream"))
                        .value(move || self.draft.with(|draft| draft.pull_branch.clone()))
                        .on_change(move |value: &str| {
                            self.draft
                                .update(|options| options.pull_branch = value.to_owned())
                        }),
                ));
                Some(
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
            }
            Action::Push => Some(
                group()
                    .child(checkbox(
                        || t!("commits.sync.pushCommitTags"),
                        move || self.draft.with(|draft| draft.tags),
                        move |checked| self.draft.update(|draft| draft.tags = checked),
                    ))
                    .child(checkbox(
                        || t!("commits.sync.forcePush"),
                        move || self.draft.with(|draft| draft.force),
                        move |checked| self.draft.update(|draft| draft.force = checked),
                    )),
            ),
            _ => None,
        };
        ui::dialog()
            .label(move || action.label())
            .on_cancel(close)
            .child(ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(ui::dialog_heading(move || action.label(), close))
                    .child(ui::dialog_description(move || match action {
                        Action::Fetch => t!("commits.sync.fetchDescription"),
                        Action::Pull => t!("commits.sync.pullDescription"),
                        _ => t!("commits.sync.pushDescription"),
                    }))
                    .child(fields)
                    .child(options)
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                ui::dialog_secondary()
                                    .w(relative(0.31))
                                    .child(text(|| t!("common.cancel")))
                                    .on_press(close),
                            )
                            .child(
                                ui::dialog_primary()
                                    .flex_1()
                                    .child(text(move || action.label()))
                                    .on_press(move || self.start(on_change.clone())),
                            ),
                    ),
                480.0,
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
        let SyncDialog {
            action,
            repo,
            source,
            ..
        } = settings;
        let options = self.draft.get_untracked();
        if self.busy.get_untracked() || !self.is_current(&repo) {
            return;
        }
        self.options.set(None);
        self.busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let target = repo.clone();
            let workspace = context.clone();
            let prepared =
                blocking(move || Request::prepare(&workspace, &target, action, options, source))
                    .await;
            if !self.is_current(&repo) {
                self.busy.set(false);
                return;
            }
            let request = match prepared {
                Ok(Ok(request)) => request,
                Ok(Err(error)) => {
                    self.busy.set(false);
                    self.notice.set(error.to_string().into());
                    return;
                }
                Err(error) => {
                    self.busy.set(false);
                    self.notice.set(error.to_string().into());
                    return;
                }
            };
            if let Some(description) = request.confirm() {
                let dialog = self
                    .confirmations
                    .alert()
                    .title(action.label())
                    .description(description)
                    .cancel("cancel", nsh_core::t!("common.cancel"));
                let dialog = if matches!(&request, Request::Push { options, .. } if options.force) {
                    dialog.destructive("confirm", nsh_core::t!("commits.sync.forcePush"))
                } else {
                    dialog.action("confirm", action.label())
                };
                let answer = dialog.show().await;
                if !self.is_current(&repo) {
                    self.busy.set(false);
                    return;
                }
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
        crate::ui::dialog()
            .label(|| nsh_core::t!("common.authPrompt.title"))
            .on_cancel(move || self.close_auth())
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(
                        || nsh_core::t!("common.authPrompt.title"),
                        move || self.close_auth(),
                    ))
                    .child(crate::ui::dialog_label(nsh_core::t!(
                        "common.authPrompt.description",
                        remote = prompt.remote
                    )))
                    .child(crate::ui::dialog_label(prompt.origin))
                    .child(crate::ui::dialog_label(|| {
                        nsh_core::t!("common.authPrompt.username")
                    }))
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("common.authPrompt.username"))
                            .placeholder(|| nsh_core::t!("repo.setup.credentialUser"))
                            .value(move || self.auth_fields.with(|fields| fields.username.clone()))
                            .on_change(move |value: &str| {
                                self.auth_fields
                                    .update(|fields| fields.username = value.to_owned())
                            }),
                    )
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("repo.setup.credentialSecret"))
                            .placeholder(|| nsh_core::t!("repo.setup.credentialSecret"))
                            .masked(true)
                            .value(move || self.auth_fields.with(|fields| fields.password.clone()))
                            .on_change(move |value: &str| {
                                self.auth_fields
                                    .update(|fields| fields.password = value.to_owned())
                            }),
                    )
                    .child(checkbox(
                        || nsh_core::t!("repo.setup.rememberCredentials"),
                        move || self.auth_fields.with(|fields| fields.remember),
                        move |checked| self.auth_fields.update(|fields| fields.remember = checked),
                    ))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.cancel")))
                                    .on_press(move || self.close_auth()),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| nsh_core::t!("common.retry")))
                                    .disabled(move || {
                                        self.auth_fields.with(|fields| {
                                            fields.username.trim().is_empty()
                                                || fields.password.is_empty()
                                        })
                                    })
                                    .on_press(move || self.retry_auth(on_change.clone())),
                            ),
                    ),
                480.0,
            ))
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
        self.notice
            .set(nsh_core::t!("status.sync.running", operation = action.label()).into());
        let flag = Arc::new(AtomicBool::new(false));
        self.running.set(Some(RunningSync {
            repo: repo.clone(),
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
        let state = match &outcome {
            Ok(Ok(skipped)) if !skipped.is_empty() => LogState::Partial,
            Ok(Ok(_)) => LogState::Succeeded,
            _ if flag.load(Ordering::Acquire) && !timed_out => LogState::Cancelled,
            _ => LogState::Failed,
        };
        self.log.record(&repo, action.key(), state);
        if !self.is_current(&repo) {
            return;
        }
        if !timed_out {
            let message = match outcome {
                Ok(Ok(skipped)) if !skipped.is_empty() => {
                    nsh_core::t!(
                        "status.sync.pushedSkipped",
                        remote = push_destination,
                        tags = skipped.join(", ")
                    )
                }
                Ok(Ok(_)) => nsh_core::t!("status.sync.completed", operation = action.label()),
                Ok(Err(error)) => {
                    if !flag.load(Ordering::Acquire)
                        && let Some(mut request) = retry
                        && let Some((remote, origin)) = auth_challenge(&error)
                        && request.set_auth_remote(&remote)
                    {
                        self.auth_prompt.set(Some(AuthPrompt {
                            action,
                            repo,
                            request,
                            remote,
                            origin,
                        }));
                    }
                    error.to_string()
                }
                Err(error) => error.to_string(),
            };
            self.notice.set(message.into());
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
                self.notice.set(
                    format!(
                        "{} Waiting for Git to stop.",
                        sync_ops::timeout_error(&action.label())
                    )
                    .into(),
                );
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
