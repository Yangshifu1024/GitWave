use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gitwave_core::{
    application::desktop_services::{
        InlineAuth, SubmoduleInfo, http_credential_origin, remote_host,
    },
    application::{
        AppContext,
        use_cases::{
            add_submodule_in_repo, deinit_submodule_in_repo, init_submodule_in_repo,
            list_submodules_in_repo, update_submodule_in_repo,
        },
    },
    domain::{
        error::{AppError, Result},
        error_codes::git::{SUBMODULE_AUTH_FAILED, SUBMODULE_TARGET_CHANGED, SYNC_CANCELLED},
        workspace::RepoRef,
    },
};
use nsh_core::{prelude::*, t};

use crate::{
    chrome::{self, glyph},
    ui,
};

#[derive(Clone, Copy)]
pub(crate) struct Submodules {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repo: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    expanded: Signal<bool>,
    adding: Signal<bool>,
    request: Signal<u64>,
    entries: Signal<Vec<SubmoduleInfo>>,
    confirm_remove: Signal<Option<(RepoRef, SubmoduleInfo)>>,
    url: Signal<String>,
    path: Signal<String>,
    auth_prompt: Signal<Option<AuthPrompt>>,
    auth: Signal<AuthFields>,
    cancel: Signal<Option<Arc<AtomicBool>>>,
    error: Signal<Option<SharedString>>,
}

#[derive(Clone)]
enum Action {
    Add { url: String, path: String },
    Init(SubmoduleInfo),
    Update(SubmoduleInfo, bool),
    Deinit(SubmoduleInfo),
}

#[derive(Clone)]
struct AuthPrompt {
    target: RepoRef,
    action: Action,
    origin: String,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct AuthFields {
    username: String,
    token: String,
    remember: bool,
}

fn challenge(error: &AppError) -> Option<String> {
    let AppError::Credential {
        code: SUBMODULE_AUTH_FAILED,
        params,
        ..
    } = error
    else {
        return None;
    };
    let url = params.iter().find(|(key, _)| *key == "url")?.1.as_str();
    http_credential_origin(url)
}

impl Action {
    fn run(
        self,
        context: &AppContext,
        repo: &RepoRef,
        flag: Option<Arc<AtomicBool>>,
        auth: Option<InlineAuth>,
    ) -> Result<&'static str> {
        let ws = &repo.workspace_id;
        let id = &repo.id;
        if let Self::Init(entry) | Self::Update(entry, _) | Self::Deinit(entry) = &self {
            let current = list_submodules_in_repo(context, ws, id)?;
            if !current.iter().any(|current| {
                current.name == entry.name && current.path == entry.path && current.url == entry.url
            }) {
                return Err(AppError::version_conflict(
                    SUBMODULE_TARGET_CHANGED,
                    "The submodule changed. Review the updated submodule list.",
                ));
            }
        }
        match self {
            Self::Add { url, path } => {
                add_submodule_in_repo(context, ws, id, url, path, flag, auth)?;
                Ok("Added submodule")
            }
            Self::Init(entry) => {
                init_submodule_in_repo(context, ws, id, &entry.name)?;
                Ok("Initialized submodule")
            }
            Self::Update(entry, recursive) => {
                update_submodule_in_repo(context, ws, id, &entry.name, recursive, flag, auth)?;
                Ok("Updated submodule")
            }
            Self::Deinit(entry) => {
                deinit_submodule_in_repo(context, ws, id, &entry.name)?;
                Ok("Unregistered submodule")
            }
        }
    }
}

impl Submodules {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repo: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            context,
            repo,
            busy,
            notice,
            expanded: signal(false),
            adding: signal(false),
            request: signal(0),
            entries: signal_with(Vec::new(), SignalEquals::Never),
            confirm_remove: signal_with(None, SignalEquals::Never),
            url: signal(String::new()),
            path: signal(String::new()),
            auth_prompt: signal_with(None, SignalEquals::Never),
            auth: signal(AuthFields::default()),
            cancel: signal_with(None, SignalEquals::Never),
            error: signal(None),
        };
        effect(move || {
            let _ = repo.get();
            state.start_request();
            state.entries.set(Vec::new());
            state.expanded.set(false);
            state.adding.set(false);
            state.confirm_remove.set(None);
            state.close_auth();
            state.error.set(None);
        });
        state
    }

    pub(crate) fn sidebar(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let disabled = move || self.busy.get() || self.repo.with(Option::is_none);
        view()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        chrome::resource_disclosure(self.expanded, chrome::glyph::DIFF, || {
                            t!("submodules.title")
                        })
                        .flex_1()
                        .disabled(disabled)
                        .on_press(move || {
                            self.set_expanded(!self.expanded.get_untracked());
                        }),
                    )
                    .child(
                        chrome::resource_add(|| t!("submodules.add.button"))
                            .disabled(disabled)
                            .on_press(move || {
                                self.url.set(String::new());
                                self.path.set(String::new());
                                self.error.set(None);
                                self.set_expanded(true);
                                self.adding.set(true);
                            }),
                    ),
            )
            .child(dynamic(move || {
                let target = self.repo.get()?;
                self.expanded.get().then(|| {
                    view()
                        .gap_1()
                        .child(self.error.get().map(ui::dialog_error))
                        .child(
                            self.entries
                                .with(Vec::is_empty)
                                .then(|| chrome::empty_resource(|| t!("submodules.empty"))),
                        )
                        .children(
                            self.entries
                                .get()
                                .into_iter()
                                .map(|entry| self.row(target.clone(), entry, on_change.clone())),
                        )
                        .child(
                            self.adding
                                .get()
                                .then(|| self.add_form(target, on_change.clone())),
                        )
                })
            }))
            .child(dynamic(move || {
                self.cancel.with(Option::is_some).then(|| {
                    chrome::panel_action()
                        .child(text(|| t!("common.cancel")))
                        .on_press(move || {
                            if let Some(flag) = self.cancel.get_untracked() {
                                flag.store(true, Ordering::Release);
                            }
                        })
                })
            }))
    }

    fn row(
        self,
        target: RepoRef,
        entry: SubmoduleInfo,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let hint = entry
            .url
            .as_deref()
            .map(remote_host)
            .unwrap_or_else(|| entry.path.clone());
        let key = if !entry.initialized {
            "submodules.notInitialized"
        } else if entry.in_sync {
            "submodules.current"
        } else {
            "submodules.updateAvailable"
        };
        let sync_label = if entry.in_sync {
            "submodules.actions.sync"
        } else {
            "submodules.actions.update"
        };
        let update = entry.clone();
        let activate = entry.clone();
        let init = on_change.clone();
        let init_target = target.clone();
        let update_target = target.clone();
        view()
            .min_w(px(0.0))
            .gap_1()
            .app_class("px-2 py-1")
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.0))
                    .child(chrome::icon(glyph::FOLDER, 12.0))
                    .child(
                        view()
                            .min_w(px(0.0))
                            .flex_1()
                            .child(
                                text(entry.name.clone())
                                    .truncate()
                                    .app_class("text-[12px] font-medium"),
                            )
                            .child(
                                text(hint)
                                    .truncate()
                                    .app_class("text-[10px] text-workbench-muted"),
                            ),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .app_class("pl-4")
                    .child(text(move || t!(key)).app_class("text-[10px] text-workbench-muted"))
                    .child((!entry.initialized).then(|| {
                        chrome::panel_action()
                            .disabled(self.busy)
                            .child(text(|| t!("submodules.actions.init")))
                            .on_press(move || {
                                if self.is_current(&init_target) {
                                    self.run(Action::Init(activate.clone()), None, init.clone());
                                }
                            })
                    }))
                    .child(entry.initialized.then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                chrome::panel_action()
                                    .disabled(self.busy)
                                    .child(text(move || t!(sync_label)))
                                    .on_press(move || {
                                        if self.is_current(&update_target) {
                                            self.run(
                                                Action::Update(update.clone(), true),
                                                None,
                                                on_change.clone(),
                                            );
                                        }
                                    }),
                            )
                            .child(
                                chrome::panel_action()
                                    .disabled(self.busy)
                                    .child(text(|| t!("submodules.actions.deinit")))
                                    .on_press(move || {
                                        if self.is_current(&target) {
                                            self.confirm_remove
                                                .set(Some((target.clone(), entry.clone())));
                                        }
                                    }),
                            )
                    })),
            )
    }

    fn add_form(self, target: RepoRef, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let credential_target = target.clone();
        view()
            .gap_1()
            .app_class("rounded-md border border-sidebar-border p-2")
            .child(
                ui::dialog_input()
                    .label(|| t!("submodules.add.urlPlaceholder"))
                    .placeholder(|| t!("submodules.add.urlPlaceholder"))
                    .value(self.url)
                    .readonly(self.busy)
                    .on_change(move |value: &str| self.url.set(value.to_owned())),
            )
            .child(
                ui::dialog_input()
                    .label(|| t!("submodules.path"))
                    .placeholder(|| t!("submodules.add.pathPlaceholder"))
                    .value(self.path)
                    .readonly(self.busy)
                    .on_change(move |value: &str| self.path.set(value.to_owned())),
            )
            .child(dynamic(move || {
                let url = self.url.with(|url| url.trim().to_owned());
                let origin =
                    http_credential_origin(&url).filter(|origin| origin.starts_with("https://"))?;
                let target = credential_target.clone();
                Some(
                    chrome::panel_action()
                        .child(text(|| t!("submodules.add.withCredentials")))
                        .disabled(move || {
                            self.busy.get() || self.path.with(|path| path.trim().is_empty())
                        })
                        .on_press(move || {
                            let path = self.path.get_untracked().trim().to_owned();
                            if !path.is_empty()
                                && self.is_current(&target)
                                && !self.busy.get_untracked()
                            {
                                self.auth.set(AuthFields::default());
                                self.auth_prompt.set(Some(AuthPrompt {
                                    target: target.clone(),
                                    action: Action::Add {
                                        url: url.clone(),
                                        path,
                                    },
                                    origin: origin.clone(),
                                }));
                            }
                        }),
                )
            }))
            .child(
                ui::dialog_actions()
                    .child(
                        chrome::panel_action()
                            .child(text(|| t!("common.cancel")))
                            .disabled(self.busy)
                            .on_press(move || self.adding.set(false)),
                    )
                    .child(
                        chrome::primary_action()
                            .child(text(|| t!("common.add")))
                            .disabled(move || {
                                self.busy.get()
                                    || self.url.with(|url| url.trim().is_empty())
                                    || self.path.with(|path| path.trim().is_empty())
                            })
                            .on_press(move || {
                                let url = self.url.get_untracked().trim().to_owned();
                                let path = self.path.get_untracked().trim().to_owned();
                                if !url.is_empty() && !path.is_empty() && self.is_current(&target) {
                                    self.run(Action::Add { url, path }, None, on_change.clone());
                                }
                            }),
                    ),
            )
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let confirm = on_change.clone();
        view()
            .child(dynamic(move || {
                self.confirm_remove
                    .get()
                    .map(|(_, entry)| self.confirm_deinit(entry, confirm.clone()))
            }))
            .child(dynamic(move || {
                self.auth_prompt
                    .get()
                    .map(|prompt| self.credentials(prompt, on_change.clone()))
            }))
    }

    fn confirm_deinit(
        self,
        entry: SubmoduleInfo,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let title = move || t!("submodules.deinit.title", name = entry.path);
        let close = move || self.confirm_remove.set(None);
        ui::dialog()
            .role(AccessibilityRole::AlertDialog)
            .label(title.clone())
            .on_cancel(close)
            .child(ui::dialog_body_in_viewport(
                view()
                    .gap_3()
                    .p_4()
                    .child(ui::dialog_heading(title, close))
                    .child(ui::dialog_description(|| {
                        t!("submodules.deinit.description")
                    }))
                    .child(
                        ui::dialog_actions()
                            .child(ui::focus_dialog_button(ui::dialog_cancel()).on_press(close))
                            .child(
                                ui::dialog_danger()
                                    .child(text(|| t!("submodules.actions.deinit")))
                                    .disabled(self.busy)
                                    .on_press(move || {
                                        if let Some((target, entry)) =
                                            self.confirm_remove.get_untracked()
                                            && self.is_current(&target)
                                        {
                                            close();
                                            self.run(
                                                Action::Deinit(entry),
                                                None,
                                                on_change.clone(),
                                            );
                                        }
                                    }),
                            ),
                    ),
                420.0,
                0.9,
                false,
            ))
    }

    fn credentials(
        self,
        prompt: AuthPrompt,
        on_change: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        let close = move || self.close_auth();
        let host = remote_host(&prompt.origin);
        let adding = matches!(&prompt.action, Action::Add { .. });
        let title = move || {
            if adding {
                t!("submodules.add.withCredentials")
            } else {
                t!("common.authPrompt.title")
            }
        };
        ui::dialog()
            .label(title)
            .on_cancel(close)
            .child(ui::dialog_body_in_viewport(
                view()
                    .gap_3()
                    .p_4()
                    .child(ui::dialog_heading(title, close))
                    .child(ui::dialog_description(move || {
                        if adding {
                            t!("submodules.add.credentialsDescription", remote = &host)
                        } else {
                            t!("common.authPrompt.description", remote = &host)
                        }
                    }))
                    .child(
                        view()
                            .gap_2()
                            .app_class("rounded-xl bg-background p-3")
                            .child(
                                ui::focused_dialog_input(close)
                                    .min_h(px(34.0))
                                    .h(px(34.0))
                                    .label(|| t!("common.authPrompt.username"))
                                    .placeholder(|| t!("common.authPrompt.username"))
                                    .value(move || self.auth.with(|auth| auth.username.clone()))
                                    .on_change(move |value: &str| {
                                        self.auth.update(|auth| auth.username = value.to_owned())
                                    }),
                            )
                            .child(
                                ui::focused_dialog_input(close)
                                    .auto_focus(false)
                                    .min_h(px(34.0))
                                    .h(px(34.0))
                                    .label(|| t!("common.authPrompt.token"))
                                    .placeholder(|| t!("common.authPrompt.token"))
                                    .masked(true)
                                    .value(move || self.auth.with(|auth| auth.token.clone()))
                                    .on_change(move |value: &str| {
                                        self.auth.update(|auth| auth.token = value.to_owned())
                                    }),
                            )
                            .child(ui::checkbox(
                                || t!("common.authPrompt.remember"),
                                move || self.auth.with(|auth| auth.remember),
                                move |checked| self.auth.update(|auth| auth.remember = checked),
                            )),
                    )
                    .child(ui::dialog_form_actions(
                        ui::dialog_cancel().w(relative(0.31)).on_press(close),
                        ui::dialog_primary()
                            .child(text(move || {
                                if adding {
                                    t!("common.add")
                                } else {
                                    t!("common.authPrompt.submit")
                                }
                            }))
                            .disabled(move || {
                                self.busy.get()
                                    || self.auth.with(|auth| {
                                        auth.username.trim().is_empty() || auth.token.is_empty()
                                    })
                            })
                            .on_press(move || {
                                let fields = self.auth.get_untracked();
                                if !self.is_current(&prompt.target)
                                    || fields.username.trim().is_empty()
                                    || fields.token.is_empty()
                                {
                                    return;
                                }
                                let auth = InlineAuth::new(
                                    fields.username.trim().to_owned(),
                                    fields.token,
                                    fields.remember,
                                )
                                .for_remote_origin(prompt.origin.clone());
                                close();
                                self.run(prompt.action.clone(), Some(auth), on_change.clone());
                            }),
                    )),
                480.0,
                0.9,
                false,
            ))
    }

    fn close_auth(self) {
        self.auth_prompt.set(None);
        self.auth.set(AuthFields::default());
    }

    fn start_request(self) -> u64 {
        let request = self.request.get_untracked().wrapping_add(1);
        self.request.set(request);
        request
    }

    fn set_expanded(self, expanded: bool) {
        let was_expanded = self.expanded.get_untracked();
        self.expanded.set(expanded);
        if expanded && !was_expanded {
            self.refresh();
        }
    }

    fn refresh(self) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        let request = self.start_request();
        let target = repo.clone();
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                list_submodules_in_repo(&context, &target.workspace_id, &target.id)
            })
            .await;
            if self.is_current(&repo) && self.request.get_untracked() == request {
                match result {
                    Ok(Ok(entries)) => self.entries.set(entries),
                    Ok(Err(error)) => self
                        .error
                        .set(Some(crate::locale::error_message(&error).into())),
                    Err(error) => self.error.set(Some(error.to_string().into())),
                }
            }
        });
    }

    fn run(self, action: Action, auth: Option<InlineAuth>, on_change: impl Fn() + 'static) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&repo) {
            return;
        }
        self.start_request();
        self.busy.set(true);
        self.error.set(None);
        let is_add = matches!(&action, Action::Add { .. });
        let network = is_add || matches!(&action, Action::Update(..));
        let retry =
            (matches!(&action, Action::Update(..)) && auth.is_none()).then(|| action.clone());
        let cancel = network.then(|| Arc::new(AtomicBool::new(false)));
        self.cancel.set(cancel.clone());
        let target = repo.clone();
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || action.run(&context, &target, cancel, auth)).await;
            self.cancel.set(None);
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok(message)) => {
                    if is_add {
                        self.adding.set(false);
                    }
                    self.notice.set(message.into());
                }
                Ok(Err(error)) => {
                    if error.code() == SYNC_CANCELLED {
                        self.notice.set(t!("status.sync.cancelled").into());
                    } else if let Some(action) = retry
                        && let Some(origin) = challenge(&error)
                    {
                        self.auth_prompt.set(Some(AuthPrompt {
                            target: repo,
                            action,
                            origin,
                        }));
                    } else {
                        self.error
                            .set(Some(crate::locale::error_message(&error).into()));
                    }
                }
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
            self.refresh();
            on_change();
        });
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.repo
            .with_untracked(|repo| repo.as_ref() == Some(target))
    }
}
