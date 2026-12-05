use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gitwave_core::{
    application::desktop_services::{
        CancelFlag, CloneProgress, CredentialStorageOutcome, InlineAuth, PreparedCloneDestination,
    },
    application::{
        AppContext, sync_ops,
        use_cases::{clone_repo_staged, init_repo, prepare_staged_clone_destination},
    },
    domain::{error::AppError, error_codes::git::SYNC_CANCELLED, workspace::RepoRef},
};
use nsh_core::{file_dialog::OpenDialog, prelude::*};

use crate::{
    chrome::{self, glyph},
    sync::auth_challenge,
    ui::{self, checkbox},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Init,
    Clone,
}

impl Mode {
    fn title(self) -> String {
        nsh_core::t!(match self {
            Self::Init => "menu.repository.init.text",
            Self::Clone => "menu.repository.clone.text",
        })
    }

    fn action(self) -> String {
        nsh_core::t!(match self {
            Self::Init => "commits.action.create",
            Self::Clone => "menu.repository.clone.label",
        })
    }
}

struct CloneRequest {
    url: String,
    path: String,
    prepared: Option<PreparedCloneDestination>,
    auth: Option<InlineAuth>,
}

enum Job {
    Init(String),
    Clone(Box<CloneRequest>),
}

enum Outcome {
    Added(RepoRef, Option<String>),
    Replace(CloneRequest),
    Authenticate(CloneRequest, String),
}

#[derive(Clone, PartialEq, Eq)]
enum Prompt {
    Replace,
    Authenticate(String),
}

#[derive(Clone, Copy)]
pub(crate) struct RepositorySetup {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    workspace: Signal<Option<SharedString>>,
    notice: Signal<SharedString>,
    git_busy: Signal<bool>,
    adding: Signal<bool>,
    mode: Signal<Option<Mode>>,
    target: Signal<Option<SharedString>>,
    destination: Signal<String>,
    url: Signal<String>,
    browsing: Signal<bool>,
    progress: Signal<Option<(SharedString, Option<f32>)>>,
    error: Signal<Option<SharedString>>,
    cancel: Signal<Option<CancelFlag>>,
    timed_out: Signal<bool>,
    prompt: Signal<Option<Prompt>>,
    pending: Stored<Option<CloneRequest>>,
    username: Signal<String>,
    password: Signal<String>,
    remember: Signal<bool>,
}

impl RepositorySetup {
    pub(crate) fn open_init(self) {
        self.open(Mode::Init);
    }

    pub(crate) fn open_clone(self) {
        self.open(Mode::Clone);
    }

    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        workspace: Signal<Option<SharedString>>,
        notice: Signal<SharedString>,
        git_busy: Signal<bool>,
        adding: Signal<bool>,
    ) -> Self {
        Self {
            owner: Owner::current(),
            context,
            workspace,
            notice,
            git_busy,
            adding,
            mode: signal(None),
            target: signal(None),
            destination: signal(String::new()),
            url: signal(String::new()),
            browsing: signal(false),
            progress: signal(None),
            error: signal(None),
            cancel: signal_with(None, SignalEquals::Never),
            timed_out: signal(false),
            prompt: signal(None),
            pending: stored(None),
            username: signal(String::new()),
            password: signal(String::new()),
            remember: signal(false),
        }
    }

    pub(crate) fn dialog(self, complete: impl Fn(RepoRef) + Copy + 'static) -> impl IntoElement {
        dynamic(move || self.mode.get().map(|mode| self.editor(mode, complete)))
    }

    fn open(self, mode: Mode) {
        if self.git_busy.get_untracked()
            || self.adding.get_untracked()
            || self.mode.with_untracked(Option::is_some)
        {
            return;
        }
        let Some(workspace) = self.workspace.get_untracked() else {
            return;
        };
        self.clear_prompt();
        self.target.set(Some(workspace));
        self.destination.set(String::new());
        self.url.set(String::new());
        self.error.set(None);
        self.progress.set(None);
        self.mode.set(Some(mode));
    }

    fn editor(self, mode: Mode, complete: impl Fn(RepoRef) + Copy + 'static) -> impl IntoElement {
        let fields_locked =
            move || self.adding.get() || self.browsing.get() || self.prompt.with(Option::is_some);
        let close = move || self.cancel_or_close();
        let close_backdrop = move || {
            if !fields_locked() {
                close();
            }
        };
        let submit_locked = move || {
            fields_locked()
                || self.git_busy.get()
                || self.destination.with(|path| path.trim().is_empty())
                || (mode == Mode::Clone && self.url.with(|url| url.trim().is_empty()))
        };
        let destination = if mode == Mode::Init {
            ui::focused_dialog_input(close).on_submit(move |_: &str| {
                if !submit_locked() {
                    self.submit(mode, complete);
                }
            })
        } else {
            ui::dialog_input()
        };
        crate::ui::dialog()
            .label(move || mode.title())
            .on_cancel(close)
            .child(ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(ui::dialog_heading_with_close(
                        move || mode.title(),
                        close,
                        move || {
                            self.browsing.get()
                                || (self.adding.get() && self.cancel.with(Option::is_none))
                        },
                    ))
                    .child(ui::dialog_description(move || {
                        nsh_core::t!(match mode {
                            Mode::Init => "commits.repo.initDescription",
                            Mode::Clone => "commits.repo.cloneDescription",
                        })
                    }))
                    .child((mode == Mode::Clone).then(|| {
                        view()
                            .gap_1()
                            .child(ui::dialog_label(|| nsh_core::t!("repo.setup.url")))
                            .child(
                                ui::focused_dialog_input(close)
                                    .label(|| nsh_core::t!("repo.setup.url"))
                                    .placeholder(|| {
                                        nsh_core::t!("commits.repo.cloneUrlPlaceholder")
                                    })
                                    .value(self.url)
                                    .readonly(fields_locked)
                                    .on_change(move |value: &str| self.url.set(value.to_owned()))
                                    .on_submit(move |_: &str| {
                                        if !submit_locked() {
                                            self.submit(mode, complete);
                                        }
                                    }),
                            )
                            .child(
                                text(move || {
                                    self.url.with(|url| {
                                        let url = url.trim();
                                        let protocol =
                                            match url.split_once("://").map(|(scheme, _)| scheme) {
                                                Some("https") => "HTTPS",
                                                Some("http") => "HTTP",
                                                Some("ssh") => "SSH",
                                                None if url.starts_with("git@") => "SSH",
                                                _ => "—",
                                            };
                                        format!(
                                            "{} {protocol}",
                                            nsh_core::t!("commits.repo.detectedProtocol")
                                        )
                                    })
                                })
                                .app_class("text-xs text-muted-foreground"),
                            )
                    }))
                    .child(
                        view()
                            .gap_1()
                            .child(ui::dialog_label(|| nsh_core::t!("repo.setup.destination")))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        destination
                                            .label(|| nsh_core::t!("repo.setup.destination"))
                                            .placeholder(|| {
                                                nsh_core::t!("repo.setup.chooseDestination")
                                            })
                                            .value(self.destination)
                                            .readonly(fields_locked)
                                            .min_w(px(0.0))
                                            .flex_1()
                                            .on_change(move |value: &str| {
                                                self.destination.set(value.to_owned())
                                            }),
                                    )
                                    .child(
                                        ui::dialog_secondary()
                                            .size(px(30.0))
                                            .px_0()
                                            .accessibility_label(|| {
                                                Some(nsh_core::t!("common.browse").into())
                                            })
                                            .child(chrome::icon(glyph::OPEN_FOLDER, 14.0))
                                            .disabled(fields_locked)
                                            .on_press(move || self.browse()),
                                    ),
                            ),
                    )
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(dynamic(move || {
                        self.progress.get().map(|(label, percent)| {
                            view()
                                .gap_1()
                                .child(
                                    nsh_base::progress()
                                        .value(percent.unwrap_or(0.0))
                                        .indeterminate(percent.is_none())
                                        .track_class("h-1.5 overflow-hidden rounded-full bg-muted")
                                        .indicator_class("h-1.5 rounded-full bg-primary"),
                                )
                                .child(text(label).app_class("text-[11px] text-muted-foreground"))
                        })
                    }))
                    .child(dynamic(move || match self.prompt.get()? {
                        Prompt::Replace => Some(
                            ui::confirm(
                                nsh_core::t!("repo.setup.replaceDescription"),
                                || {
                                    SharedString::from(nsh_core::t!(
                                        "repo.setup.replaceDestination"
                                    ))
                                },
                                true,
                                move || self.retry(None, complete),
                                move || self.clear_prompt(),
                            )
                            .into_element(),
                        ),
                        Prompt::Authenticate(origin) => {
                            Some(self.auth_editor(origin, complete).into_element())
                        }
                    }))
                    .child(ui::dialog_form_actions(
                        crate::ui::dialog_secondary()
                            .w(px(110.0))
                            .child(text(move || {
                                if self.cancel.with(Option::is_some) {
                                    nsh_core::t!("repo.setup.cancelClone")
                                } else {
                                    nsh_core::t!("common.cancel")
                                }
                            }))
                            .disabled(move || {
                                self.browsing.get()
                                    || (self.adding.get() && self.cancel.with(Option::is_none))
                            })
                            .on_press(move || self.cancel_or_close()),
                        crate::ui::dialog_primary()
                            .child(text(move || {
                                if mode == Mode::Clone && self.adding.get() {
                                    nsh_core::t!("commits.repo.cloning")
                                } else {
                                    mode.action()
                                }
                            }))
                            .disabled(submit_locked)
                            .on_press(move || self.submit(mode, complete)),
                    )),
                480.0,
                false,
                close_backdrop,
            ))
    }

    fn auth_editor(
        self,
        origin: String,
        complete: impl Fn(RepoRef) + Copy + 'static,
    ) -> impl IntoElement {
        let origin_label = origin.clone();
        view()
            .gap_2()
            .p_2()
            .app_class("rounded-md border border-border")
            .child(text(move || {
                nsh_core::t!("repo.setup.signIn", origin = origin_label)
            }))
            .child(
                ui::dialog_input()
                    .label(|| nsh_core::t!("common.authPrompt.username"))
                    .placeholder(|| nsh_core::t!("repo.setup.credentialUser"))
                    .value(self.username)
                    .on_change(move |value: &str| self.username.set(value.to_owned())),
            )
            .child(
                ui::dialog_input()
                    .label(|| nsh_core::t!("repo.setup.credentialSecret"))
                    .placeholder(|| nsh_core::t!("repo.setup.credentialSecret"))
                    .value(self.password)
                    .masked(true)
                    .on_change(move |value: &str| self.password.set(value.to_owned())),
            )
            .child(checkbox(
                || nsh_core::t!("repo.setup.rememberCredentials"),
                move || self.remember.get(),
                move |remember| self.remember.set(remember),
            ))
            .child(
                ui::dialog_actions()
                    .child(
                        ui::dialog_secondary()
                            .child(text(|| nsh_core::t!("repo.setup.cancelAuthentication")))
                            .on_press(move || self.clear_prompt()),
                    )
                    .child(
                        ui::dialog_primary()
                            .child(text(|| nsh_core::t!("repo.setup.retryClone")))
                            .disabled(move || {
                                self.username.with(|value| value.trim().is_empty())
                                    || self.password.with(String::is_empty)
                            })
                            .on_press(move || {
                                let auth = InlineAuth::new(
                                    self.username.get_untracked().trim().to_owned(),
                                    self.password.get_untracked(),
                                    self.remember.get_untracked(),
                                )
                                .for_remote_origin(origin.clone());
                                self.retry(Some(auth), complete);
                            }),
                    ),
            )
    }

    fn browse(self) {
        if self.adding.get_untracked() || self.browsing.get_untracked() {
            return;
        }
        self.browsing.set(true);
        ui::spawn_for(self.owner, async move {
            let result = pick_paths(OpenDialog::folders()).await;
            self.browsing.set(false);
            match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.first() {
                        self.destination.set(path.to_string_lossy().into_owned());
                    }
                }
                Ok(None) => {}
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn submit(self, mode: Mode, complete: impl Fn(RepoRef) + Copy + 'static) {
        let destination = self.destination.get_untracked();
        if destination.trim().is_empty() {
            return;
        }
        let path = match std::path::absolute(destination.trim()) {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(error) => {
                self.error.set(Some(error.to_string().into()));
                return;
            }
        };
        let job = match mode {
            Mode::Init => Job::Init(path),
            Mode::Clone => Job::Clone(Box::new(CloneRequest {
                url: self.url.get_untracked().trim().to_owned(),
                path,
                prepared: None,
                auth: None,
            })),
        };
        self.start(job, complete);
    }

    fn retry(self, auth: Option<InlineAuth>, complete: impl Fn(RepoRef) + Copy + 'static) {
        if self.git_busy.get_untracked() || self.adding.get_untracked() {
            return;
        }
        let Some(mut request) = self.pending.with(Option::take) else {
            return;
        };
        if self.prompt.get_untracked() == Some(Prompt::Replace) {
            request.prepared = request
                .prepared
                .take()
                .map(PreparedCloneDestination::confirm_replacement);
        }
        request.auth = auth;
        self.clear_prompt();
        self.start(Job::Clone(Box::new(request)), complete);
    }

    fn start(self, job: Job, complete: impl Fn(RepoRef) + Copy + 'static) {
        let Some((context, workspace)) = self
            .context
            .get_untracked()
            .zip(self.target.get_untracked())
        else {
            return;
        };
        if self.git_busy.get_untracked() || self.adding.get_untracked() {
            return;
        }
        self.git_busy.set(true);
        self.adding.set(true);
        self.timed_out.set(false);
        self.error.set(None);
        let progress = Arc::new(Mutex::new(None));
        let flag = Arc::new(AtomicBool::new(false));
        if matches!(&job, Job::Clone(_)) {
            self.cancel.set(Some(flag.clone()));
            self.progress.set(Some((
                nsh_core::t!("commits.repo.startingClone").into(),
                None,
            )));
            self.watch_progress(flag.clone(), progress.clone());
        } else {
            self.progress
                .set(Some((nsh_core::t!("repo.setup.initializing").into(), None)));
        }
        ui::spawn_for(self.owner, async move {
            let completed =
                blocking(move || run_job(context, workspace.to_string(), job, flag, progress))
                    .await;
            self.cancel.set(None);
            self.adding.set(false);
            self.git_busy.set(false);
            self.progress.set(None);
            match completed {
                Ok(Ok(Outcome::Added(repo, message))) => {
                    self.mode.set(None);
                    complete(repo);
                    if let Some(message) = message {
                        self.notice.set(message.into());
                    }
                }
                Ok(Ok(Outcome::Replace(request))) => self.show_prompt(request, Prompt::Replace),
                Ok(Ok(Outcome::Authenticate(request, origin))) => {
                    self.show_prompt(request, Prompt::Authenticate(origin))
                }
                Ok(Err(error)) if error.code() == SYNC_CANCELLED => {
                    if self.timed_out.get_untracked() {
                        self.error.set(Some(
                            crate::locale::error_message(&sync_ops::timeout_error("clone")).into(),
                        ));
                    } else {
                        self.notice
                            .set(nsh_core::t!("status.sync.cancelled").into());
                    }
                }
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn watch_progress(self, flag: CancelFlag, progress: Arc<Mutex<Option<CloneProgress>>>) {
        ui::spawn_for(self.owner, async move {
            let start = Instant::now();
            loop {
                timer(Duration::from_millis(100)).await;
                if !self.cancel.with_untracked(|current| {
                    current
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(active, &flag))
                }) || flag.load(Ordering::Acquire)
                {
                    break;
                }
                if start.elapsed() >= sync_ops::SYNC_OP_TIMEOUT {
                    self.timed_out.set(true);
                    flag.store(true, Ordering::Release);
                    self.progress.set(Some((
                        nsh_core::t!("repo.setup.cloneStopping").into(),
                        None,
                    )));
                    break;
                }
                let update = progress
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(progress) = update {
                    let percent = (progress.total_objects > 0).then(|| {
                        (progress.received_objects as f32 / progress.total_objects as f32).min(1.0)
                            * 100.0
                    });
                    let total = |count: u64| {
                        if count == 0 {
                            "?".to_owned()
                        } else {
                            count.to_string()
                        }
                    };
                    let label = nsh_core::t!(
                        "commits.repo.cloneProgress",
                        received = progress.received_objects,
                        total = total(progress.total_objects),
                        deltas = progress.indexed_deltas,
                        totalDeltas = total(progress.total_deltas),
                        kib = progress.received_bytes / 1024,
                    );
                    self.progress.set(Some((label.into(), percent)));
                }
            }
        });
    }

    fn show_prompt(self, request: CloneRequest, prompt: Prompt) {
        self.pending.with(|pending| *pending = Some(request));
        self.prompt.set(Some(prompt));
    }

    fn clear_prompt(self) {
        self.pending.with(|pending| *pending = None);
        self.prompt.set(None);
        self.username.set(String::new());
        self.password.set(String::new());
        self.remember.set(false);
    }

    fn cancel_or_close(self) {
        if let Some(cancel) = self.cancel.get_untracked() {
            cancel.store(true, Ordering::Release);
            self.progress.set(Some((
                nsh_core::t!("repo.setup.cancelingClone").into(),
                None,
            )));
        } else if !self.adding.get_untracked() && !self.browsing.get_untracked() {
            self.clear_prompt();
            self.mode.set(None);
        }
    }
}

fn run_job(
    context: AppContext,
    workspace: String,
    job: Job,
    cancel: CancelFlag,
    progress: Arc<Mutex<Option<CloneProgress>>>,
) -> Result<Outcome, AppError> {
    let mut request = match job {
        Job::Init(path) => {
            let repo = init_repo(&context, workspace, path)?;
            return Ok(Outcome::Added(repo, None));
        }
        Job::Clone(request) => *request,
    };
    let _registered = sync_ops::register(&workspace, &cancel);
    let destination = match request.prepared.take() {
        Some(destination) => destination,
        None => prepare_staged_clone_destination(request.path.clone(), &cancel)?,
    };
    if destination.needs_replacement_confirmation() {
        request.prepared = Some(destination);
        return Ok(Outcome::Replace(request));
    }
    let auth = request.auth.take();
    let supplied_auth = auth.is_some();
    let update = Box::new(move |update| {
        *progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(update);
    });
    let (result, storage) = clone_repo_staged(
        &context,
        workspace,
        request.url.clone(),
        &destination,
        Some(update),
        cancel.clone(),
        auth,
    );
    match result {
        Ok(clone) => {
            let previous = clone
                .retained_previous
                .map(|path| format!("Clone complete. Previous files are at {}.", path.display()));
            let credentials = match storage {
                Some(CredentialStorageOutcome::Fallback) => {
                    Some("Credentials saved in the app keyring.")
                }
                Some(CredentialStorageOutcome::Failed) => Some("Credentials could not be saved."),
                _ => None,
            };
            let message = match (previous, credentials) {
                (Some(previous), Some(credentials)) => Some(format!("{previous} {credentials}")),
                (Some(previous), None) => Some(previous),
                (None, credentials) => credentials.map(str::to_owned),
            };
            Ok(Outcome::Added(clone.repo, message))
        }
        Err(error) => {
            if !supplied_auth
                && !cancel.load(Ordering::Acquire)
                && let Some((_, origin)) = auth_challenge(&error)
            {
                request.prepared = Some(destination);
                return Ok(Outcome::Authenticate(request, origin));
            }
            Err(error)
        }
    }
}
