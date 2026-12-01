//! Sidebar list of `.gitmodules` entries, with init, update, add, and deinit.
use crate::{fetch_auth, locale, status, ui};
use gitwave_core::{
    application::{
        sync_ops,
        use_cases::{
            add_submodule_in_repo, deinit_submodule_in_repo, init_submodule_in_repo,
            list_submodules_in_repo, update_submodule_in_repo,
        },
    },
    domain::error_codes::git::{SUBMODULE_AUTH_FAILED, SYNC_CANCELLED},
    infrastructure::git::{
        credentials::{self, InlineAuth},
        remote::CancelFlag,
        submodule::SubmoduleInfo,
    },
};
use gpui_kit::{
    base::Button,
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use std::{
    future::{Future, poll_fn},
    pin::pin,
    sync::atomic::Ordering,
    task::Poll,
};

#[derive(Clone)]
enum Job {
    Init { name: String },
    Update { name: String, url: String },
    Add { url: String, path: String },
    Deinit { name: String },
}

impl Job {
    fn prompts(&self) -> bool {
        matches!(self, Self::Update { .. } | Self::Add { .. })
    }

    fn url(&self) -> &str {
        match self {
            Self::Update { url, .. } | Self::Add { url, .. } => url,
            Self::Init { .. } | Self::Deinit { .. } => "",
        }
    }
}

pub(crate) fn add_ready(url: &str, path: &str) -> bool {
    !url.trim().is_empty() && !path.trim().is_empty()
}

pub(crate) fn update_action(in_sync: bool) -> &'static str {
    locale::submodule("actions", if in_sync { "update" } else { "sync" })
}

pub(crate) fn prompt_host(url: &str, fallback: &str) -> String {
    let host = credentials::remote_host(url);
    if host.is_empty() {
        fallback.to_owned()
    } else {
        host
    }
}

pub(crate) fn job_is_current(started: u64, current: u64) -> bool {
    started == current
}

pub(crate) fn present_job_result(started: u64, current: u64, active: bool) -> bool {
    job_is_current(started, current) && active
}

fn fill(template: &str, key: &str, value: &str) -> String {
    template.replace(&format!("{{{{{key}}}}}"), value)
}

fn job_progress(job: &Job) -> &'static str {
    match job {
        Job::Add { .. } => locale::submodule("add", "button"),
        _ => locale::submodule("actions", "update"),
    }
}

fn job_operation(job: &Job) -> &'static str {
    match job {
        Job::Add { .. } => "add submodule",
        _ => "update submodule",
    }
}

pub struct Panel {
    target: crate::history::Repository,
    owner: WeakEntity<crate::repository::RepoView>,
    entries: Vec<SubmoduleInfo>,
    expanded: bool,
    loaded: bool,
    load_error: Option<String>,
    adding: bool,
    url: Option<Entity<InputState>>,
    path: Option<Entity<InputState>>,
    busy: bool,
    holds_sync: bool,
    awaiting_prompt: bool,
    credential: Option<fetch_auth::Prompt>,
    deinit: Option<Entity<DeinitPrompt>>,
    cancel: Option<CancelFlag>,
    job_generation: u64,
    generation: u64,
    active: bool,
}

impl Panel {
    pub fn new(
        target: crate::history::Repository,
        owner: WeakEntity<crate::repository::RepoView>,
    ) -> Self {
        Self {
            target,
            owner,
            entries: Vec::new(),
            expanded: true,
            loaded: false,
            load_error: None,
            adding: false,
            url: None,
            path: None,
            busy: false,
            holds_sync: false,
            awaiting_prompt: false,
            credential: None,
            deinit: None,
            cancel: None,
            job_generation: 0,
            generation: 0,
            active: false,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.generation += 1;
        if let Some(flag) = &self.cancel {
            flag.store(true, Ordering::Relaxed);
        }
        // A credential dialog is not a running transfer. Drop the sync slot
        // and close the prompt, so the repository now on screen can fetch.
        // The callback sees the bumped generation and does not retry the
        // hidden checkout.
        if self.awaiting_prompt {
            self.job_generation += 1;
            self.release_slot(cx);
            if let Some(prompt) = self.credential.take() {
                prompt.abandon(cx);
            }
        }
        if let Some(prompt) = &self.deinit {
            prompt.update(cx, |prompt, cx| {
                prompt.dismissed = true;
                cx.notify();
            });
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            list_submodules_in_repo(&target.core, &target.workspace, &target.repo)
                .map_err(|error| locale::app_error(&error))
        });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                match result {
                    Ok(entries) => {
                        panel.entries = entries;
                        panel.loaded = true;
                        panel.load_error = None;
                    }
                    Err(error) => panel.load_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn begin_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.url.is_none() {
            let url = cx.new(|cx| {
                InputState::new(window, cx).placeholder(locale::submodule("add", "urlPlaceholder"))
            });
            let path = cx.new(|cx| {
                InputState::new(window, cx).placeholder(locale::submodule("add", "pathPlaceholder"))
            });
            for input in [&url, &path] {
                cx.subscribe(input, |_: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
            }
            self.url = Some(url);
            self.path = Some(path);
        }
        self.adding = true;
        self.expanded = true;
        if let Some(url) = &self.url {
            url.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn start(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.perform(job, None, window, cx);
    }

    fn perform(
        &mut self,
        job: Job,
        auth: Option<InlineAuth>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let network = job.prompts();
        let cancel = if network {
            let Some(flag) = status::begin_sync(job_progress(&job).into(), cx) else {
                return;
            };
            flag
        } else {
            CancelFlag::default()
        };
        self.busy = true;
        self.holds_sync = network;
        self.awaiting_prompt = false;
        self.job_generation += 1;
        let started = self.job_generation;
        self.cancel = Some(cancel.clone());
        cx.notify();
        let supplied = auth.is_some();
        let target = self.target.clone();
        let operation_name = job_operation(&job);
        let guard = network.then(|| sync_ops::register(&target.workspace, &cancel));
        let operation = job.clone();
        let worker_flag = cancel.clone();
        let task = cx.background_executor().spawn(async move {
            let _guard = guard;
            run_job(&target, operation, worker_flag, auth)
        });
        let timeout = network.then(|| cx.background_executor().timer(sync_ops::SYNC_OP_TIMEOUT));
        let timeout_flag = cancel.clone();
        cx.spawn_in(window, async move |panel, cx| {
            if let Some(timeout) = timeout {
                let mut task = pin!(task);
                let mut timeout = pin!(timeout);
                let settled = poll_fn(|poll_cx| {
                    if let Poll::Ready(result) = task.as_mut().poll(poll_cx) {
                        return Poll::Ready(Some(result));
                    }
                    if timeout.as_mut().poll(poll_cx).is_ready() {
                        timeout_flag.store(true, Ordering::Relaxed);
                        return Poll::Ready(None);
                    }
                    Poll::Pending
                })
                .await;
                let timed_out = settled.is_none();
                let result = match settled {
                    Some(result) => result,
                    None => Err(sync_ops::timeout_error(operation_name)),
                };
                _ = panel.update_in(cx, |panel, window, cx| {
                    panel.apply_result(started, result, &job, supplied, window, cx);
                });
                if timed_out {
                    // The UI already moved on. Refresh only if this job is still
                    // the latest one and the view is showing it again.
                    _ = task.await;
                    _ = panel.update(cx, |panel, cx| {
                        if job_is_current(started, panel.job_generation)
                            && panel.active
                            && !panel.busy
                        {
                            panel.refresh_owner(cx);
                        }
                    });
                }
            } else {
                let result = task.await;
                _ = panel.update_in(cx, |panel, window, cx| {
                    panel.apply_result(started, result, &job, supplied, window, cx);
                });
            }
        })
        .detach();
    }

    fn apply_result(
        &mut self,
        started: u64,
        result: Result<(), gitwave_core::domain::error::AppError>,
        job: &Job,
        supplied: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !job_is_current(started, self.job_generation) {
            return;
        }
        self.cancel = None;
        let present = present_job_result(started, self.job_generation, self.active);
        match result {
            Ok(()) => {
                self.release_slot(cx);
                if present {
                    self.finish_ok(job, window, cx);
                }
            }
            Err(error)
                if present
                    && !supplied
                    && job.prompts()
                    && error.code() == SUBMODULE_AUTH_FAILED
                    && !window.has_active_dialog(cx) =>
            {
                self.awaiting_prompt = true;
                status::await_sync_credentials(cx);
                self.prompt(job.clone(), started, window, cx);
            }
            Err(error) => {
                self.release_slot(cx);
                if present {
                    if error.code() == SYNC_CANCELLED {
                        status::sync_info(locale::sync("cancelled"), cx);
                    } else {
                        status::notice(locale::app_error(&error), false, cx);
                    }
                }
            }
        }
    }

    fn release_slot(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        self.awaiting_prompt = false;
        self.cancel = None;
        if self.holds_sync {
            self.holds_sync = false;
            status::end_sync(cx);
        }
        cx.notify();
    }

    fn refresh_owner(&self, cx: &mut App) {
        let owner = self.owner.clone();
        if let Some(owner) = owner.upgrade() {
            owner.update(cx, |view, cx| view.note_submodule_changed(cx));
        }
    }

    fn prompt(&mut self, job: Job, started: u64, window: &mut Window, cx: &mut Context<Self>) {
        let url = job.url().to_owned();
        let host = prompt_host(&url, &url);
        let panel = cx.entity().downgrade();
        let prompt = fetch_auth::open(&host, window, cx, move |auth, window, cx| {
            let Some(panel) = panel.upgrade() else {
                return;
            };
            panel.update(cx, |panel, cx| {
                panel.credential = None;
                if !job_is_current(started, panel.job_generation) || !panel.active {
                    return;
                }
                let Some(auth) = auth else {
                    panel.release_slot(cx);
                    status::sync_info(locale::sync("cancelled"), cx);
                    return;
                };
                let auth = match credentials::http_credential_origin(&url) {
                    Some(origin) => auth.for_remote_origin(origin),
                    None => auth,
                };
                panel.busy = false;
                panel.awaiting_prompt = false;
                if panel.holds_sync {
                    panel.holds_sync = false;
                    status::end_sync(cx);
                }
                panel.perform(job, Some(auth), window, cx);
            });
        });
        self.credential = Some(prompt);
    }

    fn finish_ok(&mut self, job: &Job, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = false;
        let message = match job {
            Job::Init { name } => fill(locale::submodule("status", "initialized"), "name", name),
            Job::Update { name, .. } => fill(locale::submodule("status", "updated"), "name", name),
            Job::Add { path, .. } => {
                self.adding = false;
                if let Some(url) = &self.url {
                    url.update(cx, |input, cx| input.set_value("", window, cx));
                }
                if let Some(path_input) = &self.path {
                    path_input.update(cx, |input, cx| input.set_value("", window, cx));
                }
                fill(locale::submodule("status", "added"), "path", path)
            }
            Job::Deinit { name } => fill(locale::submodule("status", "deactivated"), "name", name),
        };
        let owner = self.owner.clone();
        cx.defer(move |cx| {
            status::notice(message, true, cx);
            if let Some(owner) = owner.upgrade() {
                owner.update(cx, |view, cx| view.note_submodule_changed(cx));
            }
        });
        cx.notify();
    }

    fn confirm_deinit(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || window.has_active_dialog(cx) {
            return;
        }
        let panel = cx.entity().downgrade();
        let prompt = cx.new(|_| DeinitPrompt {
            name: name.clone(),
            dismissed: false,
            closing: false,
            panel: panel.clone(),
        });
        self.deinit = Some(prompt.clone());
        let title = fill(locale::submodule("deinit", "title"), "name", &name);
        let dismiss = panel.clone();
        ui::open_dialog(window, cx, move |dialog, _, _| {
            let dismiss = dismiss.clone();
            dialog
                .centered()
                .width(px(420.))
                .rounded(px(12.))
                .bg(rgb(crate::palette::elevated()))
                .border_color(rgb(crate::palette::border()))
                .title(title.clone())
                .on_cancel(move |_, _, cx| {
                    if let Some(panel) = dismiss.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.deinit = None;
                            cx.notify();
                        });
                    }
                    true
                })
                .child(prompt.clone())
        });
    }
}

struct DeinitPrompt {
    name: String,
    dismissed: bool,
    closing: bool,
    panel: WeakEntity<Panel>,
}

impl Render for DeinitPrompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.dismissed && !self.closing {
            self.closing = true;
            cx.defer_in(window, |_, window, cx| {
                window.close_dialog(cx);
            });
        }
        let description = locale::submodule("deinit", "description");
        let name = self.name.clone();
        let confirm = self.panel.clone();
        let dismiss = self.panel.clone();
        div()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(description)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .justify_end()
                    .child(ui::button(
                        cx,
                        locale::common("cancel"),
                        true,
                        move |_, window, cx| {
                            if let Some(panel) = dismiss.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.deinit = None;
                                    cx.notify();
                                });
                            }
                            window.close_dialog(cx);
                        },
                    ))
                    .child(ui::danger(
                        cx,
                        ui::button(
                            cx,
                            locale::submodule("actions", "deinit"),
                            true,
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                if let Some(panel) = confirm.upgrade() {
                                    panel.update(cx, |panel, cx| {
                                        if !panel.active {
                                            return;
                                        }
                                        panel.deinit = None;
                                        panel.start(Job::Deinit { name: name.clone() }, window, cx);
                                    });
                                }
                            },
                        ),
                    )),
            )
    }
}

fn run_job(
    target: &crate::history::Repository,
    job: Job,
    cancel: CancelFlag,
    auth: Option<InlineAuth>,
) -> Result<(), gitwave_core::domain::error::AppError> {
    let core = &target.core;
    let workspace = &target.workspace;
    let repo = &target.repo;
    match job {
        Job::Init { name } => init_submodule_in_repo(core, workspace, repo, &name),
        Job::Update { name, .. } => {
            update_submodule_in_repo(core, workspace, repo, &name, true, Some(cancel), auth)
        }
        Job::Add { url, path } => add_submodule_in_repo(
            core,
            workspace,
            repo,
            url.trim().to_owned(),
            path.trim().to_owned(),
            Some(cancel),
            auth,
        ),
        Job::Deinit { name } => deinit_submodule_in_repo(core, workspace, repo, &name),
    }
}

impl Render for Panel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.entries.len();
        let disclosure = crate::empty::disclosure(
            locale::submodule("", "title"),
            self.expanded,
            None,
            cx.listener(|panel, _, _, cx| {
                panel.expanded = !panel.expanded;
                cx.notify();
            }),
        );
        let busy = self.busy;
        let network_blocked = status::is_sync_busy(cx) && !self.holds_sync;
        let adding = self.adding;
        let url = self.url.clone();
        let path = self.path.clone();
        let ready = url
            .as_ref()
            .zip(path.as_ref())
            .is_some_and(|(url, path)| add_ready(&url.read(cx).value(), &path.read(cx).value()));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .pr_2()
                    .child(div().flex_1().min_w_0().child(disclosure))
                    .child(add_button(busy, cx)),
            )
            .when(self.expanded, |section| {
                section
                    .when_some(self.load_error.clone(), |section, error| {
                        section.child(
                            div()
                                .px_3()
                                .text_size(px(12.))
                                .text_color(rgb(0xc23d43))
                                .child(error),
                        )
                    })
                    .when(count == 0 && self.loaded, |section| {
                        section.child(
                            div()
                                .px_3()
                                .py_1()
                                .text_size(px(12.))
                                .italic()
                                .text_color(rgb(crate::palette::text_secondary()))
                                .child(locale::submodule("", "empty")),
                        )
                    })
                    .children(self.entries.iter().enumerate().map(|(index, entry)| {
                        submodule_row(index, entry, busy, network_blocked, cx)
                    }))
                    .when(adding, |section| {
                        section.child(add_form(url, path, ready, busy, network_blocked, cx))
                    })
            })
    }
}

fn submodule_row(
    index: usize,
    entry: &SubmoduleInfo,
    busy: bool,
    network_blocked: bool,
    cx: &mut Context<Panel>,
) -> Div {
    let name = entry.name.clone();
    let url = entry.url.clone().unwrap_or_default();
    let initialized = entry.initialized;
    let in_sync = entry.in_sync;
    let detail = entry.url.clone().unwrap_or_else(|| entry.path.clone());
    let sha = entry
        .head_sha
        .as_deref()
        .map(|sha| format!(" · {}", &sha[..sha.len().min(7)]));
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .child(
            svg()
                .path("icons/blocks.svg")
                .size(px(13.))
                .text_color(rgb(crate::palette::text_muted())),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(entry.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .when(initialized, |line| {
                            let (mark, color) = if in_sync {
                                ("circle-check", crate::palette::status_success())
                            } else {
                                ("circle-alert", crate::palette::status_warning())
                            };
                            // The mark sits outside the muted text node. A
                            // parent text color replaces the svg's own color.
                            line.child(
                                svg()
                                    .path(format!("icons/{mark}.svg"))
                                    .size(px(10.))
                                    .flex_none()
                                    .text_color(rgb(color)),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .text_size(px(11.))
                                .text_color(rgb(crate::palette::text_muted()))
                                .child(div().truncate().child(detail))
                                .when_some(sha, |line, sha| line.child(sha)),
                        ),
                ),
        )
        .when(!initialized, |row| {
            let action = name.clone();
            row.child(text_button(
                ("submodule-init", index),
                locale::submodule("actions", "init"),
                "git submodule init",
                !busy,
                cx.listener(move |panel, _, window, cx| {
                    panel.start(
                        Job::Init {
                            name: action.clone(),
                        },
                        window,
                        cx,
                    );
                }),
            ))
        })
        .when(initialized, |row| {
            let update = name.clone();
            let update_url = url.clone();
            let deinit = name;
            row.child(text_button(
                ("submodule-update", index),
                update_action(in_sync),
                "git submodule update --init --recursive",
                !busy && !network_blocked,
                cx.listener(move |panel, _, window, cx| {
                    panel.start(
                        Job::Update {
                            name: update.clone(),
                            url: update_url.clone(),
                        },
                        window,
                        cx,
                    );
                }),
            ))
            .child(
                text_button(
                    ("submodule-deinit", index),
                    locale::submodule("actions", "deinit"),
                    "git submodule deinit",
                    !busy,
                    cx.listener(move |panel, _, window, cx| {
                        panel.confirm_deinit(deinit.clone(), window, cx);
                    }),
                )
                .text_color(rgb(crate::palette::text_muted())),
            )
        })
}

fn add_button(busy: bool, cx: &mut Context<Panel>) -> Button {
    let label = locale::submodule("add", "button");
    Button::new("submodule-add")
        .accessibility_label(label)
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        .disabled(busy)
        .size(px(24.))
        .flex_none()
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .hover(|button| button.bg(rgb(crate::palette::elevated())))
        .focus_visible(|button| {
            button
                .border_1()
                .border_color(rgb(crate::palette::accent()))
        })
        .child(crate::history::icon("plus", 14.))
        .on_click(cx.listener(|panel, _, window, cx| panel.begin_add(window, cx)))
}

fn add_form(
    url: Option<Entity<InputState>>,
    path: Option<Entity<InputState>>,
    ready: bool,
    busy: bool,
    network_blocked: bool,
    cx: &mut Context<Panel>,
) -> Div {
    let url_value = url.clone();
    let path_value = path.clone();
    div()
        .mx_2()
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(crate::palette::border()))
        .when_some(url, |form, url| form.child(Input::new(&url)))
        .when_some(path, |form, path| form.child(Input::new(&path)))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_1()
                .child(text_button(
                    ("submodule-add-cancel", 0usize),
                    locale::common("cancel"),
                    locale::common("cancel"),
                    !busy,
                    cx.listener(|panel, _, _, cx| {
                        panel.adding = false;
                        cx.notify();
                    }),
                ))
                .child(text_button(
                    ("submodule-add-submit", 0usize),
                    locale::common("add"),
                    locale::common("add"),
                    ready && !busy && !network_blocked,
                    cx.listener(move |panel, _, window, cx| {
                        let Some(url) = url_value.as_ref() else {
                            return;
                        };
                        let Some(path) = path_value.as_ref() else {
                            return;
                        };
                        let url = url.read(cx).value().to_string();
                        let path = path.read(cx).value().to_string();
                        if !add_ready(&url, &path) {
                            return;
                        }
                        panel.start(Job::Add { url, path }, window, cx);
                    }),
                )),
        )
}

fn text_button(
    id: impl Into<ElementId>,
    label: &'static str,
    tooltip: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .accessibility_label(label)
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .disabled(!enabled)
        .h(px(24.))
        .px_2()
        .text_size(px(12.))
        .child(label)
        .on_click(on_click)
}

#[cfg(test)]
#[path = "submodule_panel_tests.rs"]
mod tests;
