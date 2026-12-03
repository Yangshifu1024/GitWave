use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gitwave_core::{
    application::{AppContext, fetch, pull, push, sync_ops},
    domain::{
        error::{AppError, Result},
        workspace::RepoRef,
    },
    infrastructure::git::remote::{
        ConfirmedPush, PullOptions, PushRequest, list_remotes, prepare_branch_push_destination,
    },
};
use nsh_base::{alert_dialog, button};
use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub(crate) struct Sync {
    pub context: Signal<Option<AppContext>>,
    pub repository: Signal<Option<RepoRef>>,
    pub busy: Signal<bool>,
    pub notice: Signal<SharedString>,
    running: Signal<Option<RunningSync>>,
}

#[derive(Clone)]
struct RunningSync {
    repo: RepoRef,
    cancel: Arc<AtomicBool>,
    timed_out: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Fetch,
    Pull,
    Push,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
        }
    }
}

enum Request {
    Fetch,
    Pull {
        remote: String,
        options: PullOptions,
    },
    Push {
        remote: String,
        options: PushRequest,
    },
}

impl Request {
    fn prepare(context: &AppContext, selected: &RepoRef, action: Action) -> Result<Self> {
        if matches!(action, Action::Fetch) {
            return Ok(Self::Fetch);
        }
        let repo = context.open_repo(&selected.path)?;
        let head = repo.head()?;
        if !head.is_branch() {
            return Err(AppError::protocol(
                "git.sync.branch_required",
                "Check out a local branch first.",
            ));
        }
        let branch = head.shorthand()?;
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
        let remote = explicitly_configured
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
            Action::Fetch => unreachable!(),
            Action::Pull => {
                let source = configuration
                    .get_string(&format!("branch.{branch}.merge"))
                    .ok()
                    .and_then(|reference| reference.strip_prefix("refs/heads/").map(str::to_owned))
                    .filter(|_| configured.as_deref() == Some(&remote))
                    .unwrap_or_else(|| branch.to_owned());
                Ok(Self::Pull {
                    remote,
                    options: PullOptions {
                        branch: Some(source),
                        expected_destination: Some(branch.to_owned()),
                        ..PullOptions::default()
                    },
                })
            }
            Action::Push => {
                let tip = head.peel_to_commit()?.id().to_string();
                let destination = prepare_branch_push_destination(&repo, &remote, branch, &tip)?;
                Ok(Self::Push {
                    remote,
                    options: PushRequest {
                        branch: Some(branch.to_owned()),
                        confirmed: Some(ConfirmedPush {
                            tip,
                            tags: Vec::new(),
                        }),
                        destination: Some(destination),
                        ..PushRequest::default()
                    },
                })
            }
        }
    }

    fn confirm(&self) -> Option<String> {
        match self {
            Self::Fetch => None,
            Self::Pull { remote, options } => Some(format!(
                "Fast-forward {} from {remote}/{}.",
                options.expected_destination.as_deref().unwrap_or_default(),
                options.branch.as_deref().unwrap_or_default(),
            )),
            Self::Push { remote, options } => {
                let branch = options.branch.as_deref().unwrap_or_default();
                Some(format!("Push {branch} to {remote}/{branch}."))
            }
        }
    }

    fn run(self, context: &AppContext, selected: &RepoRef, flag: Arc<AtomicBool>) -> Result<()> {
        let ws = &selected.workspace_id;
        let repo = Some(selected.id.as_str());
        let _guard = sync_ops::register(ws, &flag);
        match self {
            Self::Fetch => fetch(context, ws, repo, None, None, Some(flag), None, "nsh-fetch"),
            Self::Pull { remote, options } => pull(
                context,
                ws,
                repo,
                Some(remote),
                options,
                None,
                Some(flag),
                None,
                "nsh-pull",
            ),
            Self::Push { remote, options } => push(
                context,
                ws,
                repo,
                Some(remote),
                options,
                None,
                Some(flag),
                None,
                "nsh-push",
            )
            .map(|_| ()),
        }
    }
}

impl Sync {
    pub fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        Self {
            context,
            repository,
            busy,
            notice,
            running: signal_with(None, SignalEquals::Never),
        }
    }

    pub fn controls(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let mut controls = view().flex_row().gap_1();
        for action in [Action::Fetch, Action::Pull, Action::Push] {
            let on_change = on_change.clone();
            controls = controls.child(
                button()
                    .disabled(move || self.busy.get() || self.repository.with(Option::is_none))
                    .child(text(action.label()))
                    .on_press(move || self.start(action, on_change.clone())),
            );
        }
        controls.child(dynamic(move || {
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
                    button().child(text("Cancel")).on_press(move || {
                        if let Some(running) = self.running.get_untracked()
                            && self.is_current(&running.repo)
                        {
                            running.cancel.store(true, Ordering::Release);
                            self.notice.set("Canceling sync…".into());
                        }
                    })
                })
        }))
    }

    fn start(self, action: Action, on_change: impl Fn() + 'static) {
        let Some((repo, context)) = self
            .repository
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        spawn(async move {
            let target = repo.clone();
            let workspace = context.clone();
            let prepared = blocking(move || Request::prepare(&workspace, &target, action)).await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            let request = match prepared {
                Ok(Ok(request)) => request,
                Ok(Err(error)) => {
                    self.notice.set(error.to_string().into());
                    return;
                }
                Err(error) => {
                    self.notice.set(error.to_string().into());
                    return;
                }
            };
            if let Some(description) = request.confirm() {
                let answer = alert_dialog()
                    .title(action.label())
                    .description(description)
                    .cancel("cancel", "Cancel")
                    .action("confirm", action.label())
                    .close_on_escape(true)
                    .show()
                    .await;
                if !self.is_current(&repo) {
                    return;
                }
                match answer {
                    Ok(answer) if answer.action.as_deref() == Some("confirm") => {}
                    Ok(_) => return,
                    Err(error) => {
                        self.notice.set(error.to_string().into());
                        return;
                    }
                }
            }
            if self.busy.get_untracked() || !self.is_current(&repo) {
                return;
            }
            self.busy.set(true);
            self.notice
                .set(format!("{} in progress…", action.label()).into());
            let flag = Arc::new(AtomicBool::new(false));
            self.running.set(Some(RunningSync {
                repo: repo.clone(),
                cancel: flag.clone(),
                timed_out: false,
            }));
            self.set_timeout(flag.clone(), action);
            let target = repo.clone();
            let outcome = blocking(move || request.run(&context, &target, flag)).await;
            let timed_out = self.running.with_untracked(|running| {
                running.as_ref().is_some_and(|running| running.timed_out)
            });
            self.running.set(None);
            self.busy.set(false);
            if self.is_current(&repo) {
                let message = match outcome {
                    Ok(Ok(())) => format!("{} complete", action.label()),
                    Ok(Err(error)) => error.to_string(),
                    Err(error) => error.to_string(),
                };
                if !timed_out {
                    self.notice.set(message.into());
                }
                on_change();
            }
        });
    }

    fn set_timeout(self, flag: Arc<AtomicBool>, action: Action) {
        spawn(async move {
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
                        sync_ops::timeout_error(action.label())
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
