//! Sidebar list of `.gitmodules` entries, with init, update, add, and deinit.
use crate::{fetch_auth, history::icon, locale, status, ui};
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
use std::sync::atomic::Ordering;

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

fn fill(template: &str, key: &str, value: &str) -> String {
    template.replace(&format!("{{{{{key}}}}}"), value)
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
            generation: 0,
            active: false,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.generation += 1;
        self.busy = false;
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
        self.busy = true;
        cx.notify();
        let supplied = auth.is_some();
        let target = self.target.clone();
        let cancel = CancelFlag::default();
        let flag = cancel.clone();
        let timeout = cx.background_executor().timer(sync_ops::SYNC_OP_TIMEOUT);
        cx.spawn(async move |_, _| {
            timeout.await;
            flag.store(true, Ordering::Relaxed);
        })
        .detach();
        let operation = job.clone();
        let task = cx
            .background_executor()
            .spawn(async move { run_job(&target, operation, cancel, auth) });
        let retry = job.clone();
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            _ = panel.update_in(cx, |panel, window, cx| match result {
                Ok(()) => panel.finish_ok(&job, window, cx),
                Err(error)
                    if !supplied
                        && job.prompts()
                        && error.code() == SUBMODULE_AUTH_FAILED
                        && !window.has_active_dialog(cx) =>
                {
                    panel.prompt(retry, window, cx);
                }
                Err(error) => {
                    panel.busy = false;
                    if error.code() == SYNC_CANCELLED {
                        status::sync_info(locale::sync("cancelled"), cx);
                    } else {
                        status::notice(locale::app_error(&error), false, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn prompt(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let url = job.url().to_owned();
        let host = prompt_host(&url, &url);
        let panel = cx.entity().downgrade();
        fetch_auth::open(&host, window, cx, move |auth, window, cx| {
            let Some(panel) = panel.upgrade() else {
                return;
            };
            panel.update(cx, |panel, cx| {
                let Some(auth) = auth else {
                    panel.busy = false;
                    status::sync_info(locale::sync("cancelled"), cx);
                    cx.notify();
                    return;
                };
                let auth = match credentials::http_credential_origin(&url) {
                    Some(origin) => auth.for_remote_origin(origin),
                    None => auth,
                };
                panel.perform(job, Some(auth), window, cx);
            });
        });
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
        let title = fill(locale::submodule("deinit", "title"), "name", &name);
        let description = locale::submodule("deinit", "description");
        let panel = cx.entity().downgrade();
        ui::open_dialog(window, cx, move |dialog, _, _| {
            let dismiss = panel.clone();
            let confirm = panel.clone();
            let confirmed = name.clone();
            dialog
                .centered()
                .width(px(420.))
                .title(title.clone())
                .child(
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
                                    locale::common("cancel"),
                                    true,
                                    move |_, window, cx| {
                                        if let Some(panel) = dismiss.upgrade() {
                                            let _ = panel;
                                        }
                                        window.close_dialog(cx);
                                    },
                                ))
                                .child(ui::danger(ui::button(
                                    locale::submodule("actions", "deinit"),
                                    true,
                                    move |_, window, cx| {
                                        window.close_dialog(cx);
                                        if let Some(panel) = confirm.upgrade() {
                                            panel.update(cx, |panel, cx| {
                                                panel.start(
                                                    Job::Deinit {
                                                        name: confirmed.clone(),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    },
                                ))),
                        ),
                )
        });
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
        let header = if count == 0 {
            crate::empty::section_title(locale::submodule("", "title")).into_any_element()
        } else {
            crate::empty::disclosure(
                locale::submodule("", "title"),
                self.expanded,
                None,
                cx.listener(|panel, _, _, cx| {
                    panel.expanded = !panel.expanded;
                    cx.notify();
                }),
            )
            .into_any_element()
        };
        let show_body = count == 0 || self.expanded;
        let busy = self.busy;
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
            .child(header)
            .when(show_body, |section| {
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
                                .text_color(rgb(0x55555b))
                                .child(locale::submodule("", "empty")),
                        )
                    })
                    .children(
                        self.entries
                            .iter()
                            .enumerate()
                            .map(|(index, entry)| submodule_row(index, entry, busy, cx)),
                    )
                    .child(if adding {
                        add_form(url, path, ready, busy, cx).into_any_element()
                    } else {
                        add_button(busy, cx).into_any_element()
                    })
            })
    }
}

fn submodule_row(index: usize, entry: &SubmoduleInfo, busy: bool, cx: &mut Context<Panel>) -> Div {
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
        .child(icon("blocks", 13.))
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
                        .text_size(px(11.))
                        .text_color(rgb(0x55555b))
                        .when(initialized, |line| {
                            line.child(icon(
                                if in_sync {
                                    "circle-check"
                                } else {
                                    "circle-alert"
                                },
                                10.,
                            ))
                        })
                        .child(div().truncate().child(detail))
                        .when_some(sha, |line, sha| line.child(sha)),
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
                !busy,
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
            .child(text_button(
                ("submodule-deinit", index),
                locale::submodule("actions", "deinit"),
                "git submodule deinit",
                !busy,
                cx.listener(move |panel, _, window, cx| {
                    panel.confirm_deinit(deinit.clone(), window, cx);
                }),
            ))
        })
}

fn add_button(busy: bool, cx: &mut Context<Panel>) -> Div {
    div().px_2().child(text_button(
        ("submodule-add", 0usize),
        locale::submodule("add", "button"),
        locale::submodule("add", "button"),
        !busy,
        cx.listener(|panel, _, window, cx| panel.begin_add(window, cx)),
    ))
}

fn add_form(
    url: Option<Entity<InputState>>,
    path: Option<Entity<InputState>>,
    ready: bool,
    busy: bool,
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
        .border_color(rgb(0xdbdbdd))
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
                    ready && !busy,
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
