//! Run the shared clone operation from the private workbench.
use crate::{Workbench, fetch_auth, locale, repository_add::PickedPath, status, ui};
use gitwave_core::{
    application::{
        AppContext, sync_ops,
        use_cases::{clone_repo_staged, prepare_staged_clone_destination},
    },
    domain::error_codes::git::SYNC_CANCELLED,
    infrastructure::git::{
        credentials::{CredentialStorageOutcome, InlineAuth},
        remote::CancelFlag,
        repo_adapter::{CloneProgress, PreparedCloneDestination},
    },
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

actions!(repository_clone, [CloneRepository]);

fn text(key: &str) -> &'static str {
    locale::commit_message("repo", key)
}

pub(crate) fn open(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    let Some(workspace) = view.workspace.filter(|_| view.catalog.editable) else {
        return;
    };
    let id = view.catalog.workspaces[workspace].id.clone();
    let core = view.catalog.context.clone();
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));
    let form = cx.new(|cx| Form::new(owner.downgrade(), core, id, window, cx));
    let initial = form.read(cx).url.read(cx).focus_handle(cx);
    window.open_dialog(cx, move |dialog, window, _| {
        let cancel = form.clone();
        let dismissed = form.clone();
        let close = form.clone();
        ui::dialog_surface(
            ui::ref_dialog_shell(dialog, window)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| cancel.read(cx).cancel.is_none())
                .on_close(move |_, _, cx| dismissed.update(cx, |form, _| form.closed = true)),
            window,
            text("cloneTitle"),
            0.9,
            480.,
            form.clone(),
        )
        .title(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("repository-clone-heading")
                        .role(Role::Heading)
                        .child(text("cloneTitle")),
                )
                .child(
                    gpui_kit::base::Button::new("close-clone")
                        .accessibility_label(locale::commit_message("action", "close"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(0xdfdfdf))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(crate::history::icon("x", 14.))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |form, cx| form.cancel(window, cx))
                        }),
                ),
        )
    });
    initial.focus(window, cx);
}

struct Form {
    owner: WeakEntity<Workbench>,
    core: AppContext,
    workspace: String,
    url: Entity<InputState>,
    destination: Entity<InputState>,
    picked_path: Option<PickedPath>,
    browsing: bool,
    closed: bool,
    cancel: Option<CancelFlag>,
    awaiting_credentials: bool,
    progress: Option<CloneProgress>,
    error: Option<String>,
}

struct CloneRequest {
    url: String,
    destination: CloneDestination,
}

enum CloneDestination {
    New(String),
    Prepared(PreparedCloneDestination),
}

impl Form {
    fn new(
        owner: WeakEntity<Workbench>,
        core: AppContext,
        workspace: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url = cx.new(|cx| InputState::new(window, cx).placeholder(text("cloneUrlPlaceholder")));
        let destination = cx.new(|cx| InputState::new(window, cx).placeholder("./repo"));
        cx.subscribe_in(
            &url,
            window,
            |form, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => form.submit(window, cx),
                InputEvent::Change => {
                    form.error = None;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        cx.subscribe(&destination, |form, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value();
                form.picked_path
                    .take_if(|picked| picked.display != value.as_str());
                form.error = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            owner,
            core,
            workspace,
            url,
            destination,
            picked_path: None,
            browsing: false,
            closed: false,
            cancel: None,
            awaiting_credentials: false,
            progress: None,
            error: None,
        }
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.browsing || self.cancel.is_some() {
            return;
        }
        self.browsing = true;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(text("destinationPath").into()),
        });
        cx.spawn_in(window, async move |form, cx| {
            let selected = picker
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            _ = form.update_in(cx, |form, window, cx| {
                form.browsing = false;
                if form.closed {
                    return;
                }
                match selected {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first() {
                            if let Some(path) = path.to_str() {
                                let picked = PickedPath::new(path);
                                form.destination.update(cx, |input, cx| {
                                    input.set_value(picked.display.clone(), window, cx);
                                });
                                form.picked_path = Some(picked);
                                form.error = None;
                            } else {
                                form.error = Some(
                                    locale::label(
                                        "The folder path could not be read",
                                        "无法读取目录路径",
                                    )
                                    .into(),
                                );
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => form.error = Some(error),
                }
                form.destination.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value();
        let url = url.trim_matches(locale::web_whitespace);
        let destination = self.destination.read(cx).value();
        let destination = self
            .picked_path
            .as_ref()
            .filter(|picked| picked.display == destination.as_str())
            .map_or_else(
                || destination.trim_matches(locale::web_whitespace),
                |picked| picked.path.as_str(),
            );
        if self.closed
            || self.browsing
            || self.cancel.is_some()
            || url.is_empty()
            || destination.is_empty()
        {
            return;
        }
        let Some(cancel) = status::begin_sync(text("cloning").into(), cx) else {
            return;
        };
        self.cancel = Some(cancel.clone());
        let request = CloneRequest {
            url: url.to_owned(),
            destination: CloneDestination::New(destination.to_owned()),
        };
        self.start(request, cancel, None, window, cx);
    }

    fn start(
        &mut self,
        request: CloneRequest,
        cancel: CancelFlag,
        auth: Option<InlineAuth>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.progress = None;
        cx.notify();

        let CloneRequest { url, destination } = request;
        let worker_url = url.clone();
        let can_prompt = auth.is_none();
        let workspace = self.workspace.clone();
        let worker_workspace = workspace.clone();
        let core = self.core.clone();
        let owner = self.owner.clone();
        let executor = cx.background_executor().clone();
        let progress = Arc::new(Mutex::new(None));
        let posted = Arc::clone(&progress);
        let worker_cancel = cancel.clone();
        let registration = sync_ops::register(&workspace, &cancel);
        let worker = executor.spawn(async move {
            let _registration = registration;
            let destination = match destination {
                CloneDestination::Prepared(destination) => destination,
                CloneDestination::New(path) => {
                    match prepare_staged_clone_destination(path, &worker_cancel) {
                        Ok(destination) => destination,
                        Err(error) => return (Err(error), None, None),
                    }
                }
            };
            let handler = Box::new(move |update| {
                *posted
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(update);
            });
            let (result, storage) = clone_repo_staged(
                &core,
                worker_workspace,
                worker_url,
                &destination,
                Some(handler),
                worker_cancel,
                auth,
            );
            (result, storage, Some(destination))
        });
        let progress_cancel = cancel.clone();
        let animation = cx.spawn_in(window, async move |form, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                if progress_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let next = progress
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(next) = next {
                    _ = form.update_in(cx, |form, _, cx| {
                        if form.owns(&progress_cancel) {
                            form.progress = Some(next);
                            cx.notify();
                        }
                    });
                }
            }
        });
        let deadline_flag = cancel.clone();
        let deadline = cx.spawn_in(window, async move |form, cx| {
            cx.background_executor()
                .timer(sync_ops::SYNC_OP_TIMEOUT)
                .await;
            deadline_flag.store(true, Ordering::Relaxed);
            _ = form.update_in(cx, |form, window, cx| {
                if form.settle(&deadline_flag, cx) {
                    form.error = Some(locale::app_error(&sync_ops::timeout_error("clone")));
                    form.url.read(cx).focus_handle(cx).focus(window, cx);
                }
            });
        });
        cx.spawn_in(window, async move |form, cx| {
            let (result, storage, destination) = worker.await;
            drop(animation);
            drop(deadline);
            _ = cx.update(|window, cx| {
                if can_prompt
                    && let Some(destination) = destination
                    && let Err(error) = &result
                    && let Some(challenge) = fetch_auth::challenge(error)
                    && form
                        .update(cx, |form, cx| {
                            form.request_credentials(
                                CloneRequest {
                                    url,
                                    destination: CloneDestination::Prepared(destination),
                                },
                                challenge,
                                &cancel,
                                window,
                                cx,
                            )
                        })
                        .unwrap_or(false)
                {
                    return;
                }
                let current = form
                    .update(cx, |form, cx| form.settle(&cancel, cx))
                    .unwrap_or(false);
                if current {
                    match storage {
                        Some(CredentialStorageOutcome::Fallback) => {
                            status::sync_info(locale::sync("credentialFallback"), cx)
                        }
                        Some(CredentialStorageOutcome::Failed) => {
                            status::notice(locale::sync("credentialSaveFailed"), false, cx)
                        }
                        _ => {}
                    }
                }
                match result {
                    Ok(repo) => {
                        _ = owner.update(cx, |owner, cx| {
                            owner.repositories_added(&workspace, vec![repo], current, cx)
                        });
                        if current {
                            _ = form.update(cx, |form, cx| form.cancel(window, cx));
                        }
                    }
                    Err(error) if current => {
                        _ = form.update(cx, |form, cx| {
                            form.error = if error.code() == SYNC_CANCELLED {
                                status::sync_info(locale::sync("cancelled"), cx);
                                None
                            } else {
                                Some(locale::app_error(&error))
                            };
                            if !form.closed {
                                form.url.read(cx).focus_handle(cx).focus(window, cx);
                            }
                            cx.notify();
                        });
                    }
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    fn request_credentials(
        &mut self,
        request: CloneRequest,
        (remote, origin): (String, String),
        cancel: &CancelFlag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.closed || !self.owns(cancel) || cancel.load(Ordering::Relaxed) {
            return false;
        }
        self.awaiting_credentials = true;
        self.progress = None;
        status::await_sync_credentials(cx);
        let form = cx.weak_entity();
        let cancel = cancel.clone();
        fetch_auth::open(&remote, window, cx, move |auth, window, cx| {
            _ = form.update(cx, |form, cx| {
                if !form.owns(&cancel) {
                    return;
                }
                form.awaiting_credentials = false;
                let Some(auth) = auth.filter(|_| !form.closed && !cancel.load(Ordering::Relaxed))
                else {
                    form.cancel(window, cx);
                    return;
                };
                status::resume_sync(text("cloning").into(), cancel.clone(), cx);
                form.start(
                    request,
                    cancel,
                    Some(auth.for_remote_origin(origin)),
                    window,
                    cx,
                );
            });
        });
        cx.notify();
        true
    }

    fn owns(&self, flag: &CancelFlag) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, flag))
    }

    fn settle(&mut self, flag: &CancelFlag, cx: &mut Context<Self>) -> bool {
        if !self.owns(flag) {
            return false;
        }
        self.cancel = None;
        self.awaiting_credentials = false;
        self.progress = None;
        status::end_sync(cx);
        cx.notify();
        true
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awaiting_credentials {
            return;
        }
        if let Some(cancel) = self.cancel.clone() {
            cancel.store(true, Ordering::Relaxed);
            self.settle(&cancel, cx);
            status::sync_info(locale::sync("cancelled"), cx);
            self.url.read(cx).focus_handle(cx).focus(window, cx);
        } else if !self.closed {
            self.closed = true;
            window.close_dialog(cx);
        }
    }

    fn progress_bar(&self) -> Div {
        let (label, proportion) = if self
            .cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            (
                locale::label("Stopping clone…", "正在停止克隆…").to_owned(),
                0.,
            )
        } else if let Some(p) = &self.progress {
            let total = |total: u64| {
                if total == 0 {
                    "?".into()
                } else {
                    total.to_string()
                }
            };
            let label = text("cloneProgress")
                .replace("{{received}}", &p.received_objects.to_string())
                .replace("{{total}}", &total(p.total_objects))
                .replace("{{deltas}}", &p.indexed_deltas.to_string())
                .replace("{{totalDeltas}}", &total(p.total_deltas))
                .replace(
                    "{{kib}}",
                    &(p.received_bytes / 1024 + u64::from(p.received_bytes % 1024 >= 512))
                        .to_string(),
                );
            let ratio = if p.total_objects == 0 {
                0.08
            } else {
                (p.received_objects as f32 / p.total_objects as f32).min(1.)
            };
            (label, ratio)
        } else {
            (text("startingClone").into(), 0.08)
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .h(px(6.))
                    .overflow_hidden()
                    .rounded(px(3.))
                    .bg(rgb(0xe3e3e7))
                    .child(div().h_full().w(relative(proportion)).bg(rgb(0x0485f7))),
            )
            .child(div().text_size(px(11.)).child(label))
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let url = self.url.read(cx).value();
        let destination = self.destination.read(cx).value();
        let busy = self.cancel.is_some();
        let can_submit = !url.trim_matches(locale::web_whitespace).is_empty()
            && !destination.trim_matches(locale::web_whitespace).is_empty()
            && !busy
            && !self.browsing
            && !status::is_sync_busy(cx);
        let protocol = if url.is_empty() {
            "—"
        } else if url.starts_with("git@") || url.starts_with("ssh://") {
            "ssh"
        } else {
            "https"
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(text("cloneDescription"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(text("urlLabel"))
                    .child(
                        Input::new(&self.url)
                            .disabled(busy)
                            .aria_label(text("urlLabel")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .child(format!("{} {protocol}", text("detectedProtocol"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(text("destinationPath"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div().min_w_0().flex_1().child(
                                    Input::new(&self.destination)
                                        .disabled(busy)
                                        .aria_label(text("destinationPath")),
                                ),
                            )
                            .child(
                                gpui_kit::base::Button::new("browse-clone-destination")
                                    .disabled(busy || self.browsing)
                                    .accessibility_label(locale::label(
                                        "Browse for directory",
                                        "浏览目录",
                                    ))
                                    .size(px(30.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(crate::history::icon("folder-open", 14.))
                                    .on_click(
                                        cx.listener(|form, _, window, cx| form.browse(window, cx)),
                                    ),
                            ),
                    ),
            )
            .when_some(self.error.as_ref(), |body, error| {
                body.child(
                    div()
                        .id("clone-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error.clone()),
                )
            })
            .when(busy && !self.awaiting_credentials, |body| {
                body.child(self.progress_bar())
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        ui::button(
                            locale::commit_message("action", "cancel"),
                            true,
                            cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::primary(ui::button(
                            if busy {
                                text("cloning")
                            } else {
                                locale::commit_message("action", "clone")
                            },
                            can_submit,
                            cx.listener(|form, _, window, cx| form.submit(window, cx)),
                        ))
                        .flex_1(),
                    ),
            )
    }
}
