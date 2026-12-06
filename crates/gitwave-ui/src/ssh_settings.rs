use std::path::PathBuf;

use gitwave_core::application::desktop_services::{
    SshKey, SshKeyList, SshTestResult, expand_tilde,
};
use gitwave_core::application::{add_ssh_key, delete_ssh_key, list_ssh_keys, test_ssh_connection};
use nsh_core::{LiveRegion, element::pick_paths, file_dialog::OpenDialog, prelude::*, t};

use crate::{chrome, ui};

const KEY_ROW_HEIGHT: f32 = 50.0;

fn section_card() -> View {
    view()
        .app_class("gap-2 rounded-(--radius) border border-border bg-card p-3 text-card-foreground")
}

fn section_heading(title: &'static str) -> Text {
    text(move || t!(title))
        .role(AccessibilityRole::Header)
        .accessibility_level(3_u32)
        .app_class("text-[13px] font-semibold")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Add,
    Test,
}

enum KeyAction {
    Refresh,
    Add(String),
    Remove(PathBuf),
}

#[derive(Clone, Copy)]
pub(crate) struct SshSettings {
    owner: Owner,
    keys: Signal<Option<SshKeyList>>,
    busy: Signal<bool>,
    form: Signal<Option<Form>>,
    path: Signal<String>,
    host: Signal<String>,
    user: Signal<String>,
    result: Signal<Option<SshTestResult>>,
    error: Signal<Option<SharedString>>,
}

impl SshSettings {
    pub(crate) fn new() -> Self {
        Self {
            owner: Owner::current(),
            keys: signal(None),
            busy: signal(false),
            form: signal(None),
            path: signal(String::new()),
            host: signal(String::new()),
            user: signal("git".to_owned()),
            result: signal(None),
            error: signal(None),
        }
    }

    pub(crate) fn open(self) {
        self.form.set(None);
        self.result.set(None);
        self.keys.set(None);
        self.run(KeyAction::Refresh);
    }

    pub(crate) fn busy(self) -> bool {
        self.busy.get()
    }

    pub(crate) fn dismiss_inline(self) -> bool {
        if !self.busy.get_untracked() && self.form.with_untracked(Option::is_some) {
            self.form.set(None);
            self.error.set(None);
            return true;
        }
        false
    }

    pub(crate) fn panel(self) -> impl IntoElement {
        view()
            .gap_4()
            .child(self.header())
            .child(dynamic(move || {
                self.error.get().map(|error| {
                    view()
                        .role(AccessibilityRole::Alert)
                        .child(ui::dialog_error(error))
                })
            }))
            .child(dynamic(move || match self.form.get() {
                Some(Form::Add) => Some(self.add_form().into_element()),
                Some(Form::Test) => Some(self.test_form().into_element()),
                None => None,
            }))
            .child(dynamic(move || {
                self.result.get().map(|result| {
                    let title = if result.success {
                        "ssh.test.success"
                    } else {
                        "ssh.test.failed"
                    };
                    section_card()
                        .accessibility_live_region(|| LiveRegion::Polite)
                        .child(section_heading(title))
                        .child(text(result.message).select_text().app_class("text-sm"))
                })
            }))
            .child(dynamic(move || self.key_status()))
    }

    fn header(self) -> impl IntoElement {
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                text(|| t!("settings.sections.ssh"))
                    .role(AccessibilityRole::Header)
                    .accessibility_level(2_u32)
                    .app_class("text-base font-semibold"),
            )
            .child(
                ui::dialog_actions()
                    .child(
                        ui::dialog_secondary()
                            .child(text(|| t!("common.refresh")))
                            .disabled(self.busy)
                            .on_press(move || self.run(KeyAction::Refresh)),
                    )
                    .child(
                        ui::dialog_secondary()
                            .child(text(|| t!("ssh.actions.testConnection")))
                            .disabled(self.busy)
                            .on_press(move || self.show_form(Form::Test)),
                    )
                    .child(
                        ui::dialog_primary()
                            .child(text(|| t!("ssh.actions.addKey")))
                            .disabled(move || self.busy() || !self.agent_running())
                            .on_press(move || self.show_form(Form::Add)),
                    ),
            )
    }

    fn agent_running(self) -> bool {
        self.keys
            .with(|keys| keys.as_ref().is_some_and(|keys| keys.agent_running))
    }

    fn key_status(self) -> Option<AnyElement> {
        self.keys.with(|keys| match keys {
            Some(keys) if !keys.agent_running => Some(
                section_card()
                    .child(section_heading("ssh.agentDown.title"))
                    .child(ui::dialog_description(|| t!("ssh.agentDown.description")))
                    .child(dynamic(move || self.agent_action()))
                    .into_element(),
            ),
            Some(keys) if keys.keys.is_empty() => Some(
                section_card()
                    .child(section_heading("ssh.empty.title"))
                    .child(ui::dialog_description(|| t!("ssh.empty.description")))
                    .into_element(),
            ),
            Some(_) => Some(self.key_list().into_element()),
            None if self.busy.get() => Some(
                section_card()
                    .accessibility_live_region(|| LiveRegion::Polite)
                    .child(ui::dialog_description(|| t!("ssh.loading")))
                    .into_element(),
            ),
            _ => None,
        })
    }

    fn agent_action(self) -> Option<AnyElement> {
        #[cfg(target_os = "windows")]
        {
            self.form.with(Option::is_none).then(|| {
                ui::dialog_secondary()
                    .self_start()
                    .child(text(|| t!("ssh.agentDown.startButton")))
                    .disabled(self.busy)
                    .on_press(move || self.start_agent())
                    .into_element()
            })
        }
        #[cfg(not(target_os = "windows"))]
        {
            None
        }
    }

    fn key_list(self) -> impl IntoElement {
        virtual_list(
            move || {
                self.keys
                    .with(|keys| keys.as_ref().map_or(0, |keys| keys.keys.len()))
            },
            move |row| {
                let key = self
                    .keys
                    .with(|keys| keys.as_ref()?.keys.get(row.index()).cloned());
                key.map_or_else(view, |key| self.key_row(key))
            },
        )
        .app_class("rounded-(--radius) border border-border bg-card text-card-foreground")
        .estimated_item_size(px(KEY_ROW_HEIGHT))
        .h(move || {
            px(self
                .keys
                .with(|keys| keys.as_ref().map_or(0, |keys| keys.keys.len().min(4)) as f32)
                * KEY_ROW_HEIGHT
                + 2.0)
        })
    }

    fn key_row(self, key: SshKey) -> View {
        let path = key.path;
        let can_unload = !path.as_os_str().is_empty();
        let name = if can_unload {
            path.display().to_string()
        } else {
            key.comment
        };
        let unload_name = name.clone();
        view()
            .h(px(KEY_ROW_HEIGHT))
            .w_full()
            .flex_row()
            .items_center()
            .gap_3()
            .app_class("border-b border-border px-3")
            .child(chrome::icon(chrome::glyph::KEY, 15.0).app_class("text-muted-foreground"))
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.0))
                    .gap_1()
                    .child(
                        text(name.clone())
                            .truncate()
                            .tooltip(chrome::tooltip_label(name))
                            .app_class("text-[13px] font-medium"),
                    )
                    .child(
                        text(key.fingerprint.clone())
                            .truncate()
                            .select_text()
                            .tooltip(chrome::tooltip_label(key.fingerprint))
                            .app_class("font-mono text-[11px] text-muted-foreground"),
                    ),
            )
            .child(
                ui::dialog_secondary()
                    .accessibility_label(move || {
                        Some(t!("ssh.actions.unloadKey", key = unload_name.clone()).into())
                    })
                    .child(text(|| t!("ssh.actions.unload")))
                    .disabled(move || self.busy() || !can_unload)
                    .on_press(move || self.run(KeyAction::Remove(path.clone()))),
            )
    }

    fn show_form(self, form: Form) {
        if self.busy.get_untracked() {
            return;
        }
        self.form.set(Some(form));
        self.error.set(None);
        self.result.set(None);
        if form == Form::Add {
            self.path.set(String::new());
        }
    }

    fn add_form(self) -> impl IntoElement {
        section_card()
            .child(section_heading("ssh.actions.addKey"))
            .child(ui::dialog_label(|| t!("ssh.add.keyPath")))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        ui::dialog_input()
                            .flex_1()
                            .min_w(px(0.0))
                            .label(|| t!("ssh.add.keyPath"))
                            .value(self.path)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.path.set(value.to_owned())),
                    )
                    .child(
                        ui::dialog_secondary()
                            .child(text(|| t!("common.browse")))
                            .disabled(self.busy)
                            .on_press(move || self.browse()),
                    ),
            )
            .child(ui::dialog_description(|| t!("ssh.add.hint")))
            .child(
                ui::dialog_actions().child(self.cancel_button()).child(
                    ui::dialog_primary()
                        .child(text(|| t!("ssh.actions.add")))
                        .disabled(move || {
                            self.busy() || self.path.with(|path| path.trim().is_empty())
                        })
                        .on_press(move || self.run(KeyAction::Add(self.path.get_untracked()))),
                ),
            )
    }

    fn test_form(self) -> impl IntoElement {
        section_card()
            .child(section_heading("ssh.actions.testConnection"))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(168.0))
                            .gap_1()
                            .child(ui::dialog_label(|| t!("ssh.test.host")))
                            .child(
                                ui::dialog_input()
                                    .label(|| t!("ssh.test.host"))
                                    .value(self.host)
                                    .readonly(self.busy)
                                    .on_change(move |value: &str| self.host.set(value.to_owned())),
                            ),
                    )
                    .child(
                        view()
                            .w(px(132.0))
                            .gap_1()
                            .child(ui::dialog_label(|| t!("ssh.test.user")))
                            .child(
                                ui::dialog_input()
                                    .label(|| t!("ssh.test.user"))
                                    .value(self.user)
                                    .readonly(self.busy)
                                    .on_change(move |value: &str| self.user.set(value.to_owned())),
                            ),
                    ),
            )
            .child(
                ui::dialog_actions().child(self.cancel_button()).child(
                    ui::dialog_primary()
                        .child(text(|| t!("ssh.test.run")))
                        .disabled(move || {
                            self.busy()
                                || self.host.with(|host| host.trim().is_empty())
                                || self.user.with(|user| user.trim().is_empty())
                        })
                        .on_press(move || self.test()),
                ),
            )
    }

    fn cancel_button(self) -> impl IntoElement {
        ui::dialog_cancel().disabled(self.busy).on_press(move || {
            self.dismiss_inline();
        })
    }

    fn browse(self) {
        if self.busy.get_untracked() {
            return;
        }
        let request = pick_paths(OpenDialog::files().title(nsh_core::t!("ssh.add.chooseKey")));
        self.busy.set(true);
        ui::spawn_for(self.owner, async move {
            let result = request.await;
            self.busy.set(false);
            match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        if let Ok(path) = path.into_os_string().into_string() {
                            self.path.set(path);
                            self.error.set(None);
                        } else {
                            self.error
                                .set(Some(nsh_core::t!("ssh.add.invalidPath").into()));
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => self.error.set(Some(error.into())),
            }
        });
    }

    fn run(self, action: KeyAction) {
        if self.busy.get_untracked() {
            return;
        }
        let finish_add = matches!(action, KeyAction::Add(_));
        self.busy.set(true);
        self.error.set(None);
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || update_keys(action)).await;
            self.busy.set(false);
            match result {
                Ok(Ok(keys)) => {
                    self.keys.set(Some(keys));
                    if finish_add {
                        self.form.set(None);
                        self.path.set(String::new());
                    }
                }
                Ok(Err(error)) => self.error.set(Some(error.into_message().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn test(self) {
        if self.busy.get_untracked() {
            return;
        }
        let (host, user) = (self.host.get_untracked(), self.user.get_untracked());
        if host.trim().is_empty() || user.trim().is_empty() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        self.result.set(None);
        ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                test_ssh_connection(host.trim().to_owned(), user.trim().to_owned())
            })
            .await;
            self.busy.set(false);
            match result {
                Ok(Ok(result)) => self.result.set(Some(result)),
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    #[cfg(target_os = "windows")]
    fn start_agent(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        ui::spawn_for(self.owner, async move {
            let starting = blocking(gitwave_core::application::start_ssh_agent_service).await;
            match starting {
                Ok(Ok(())) => {
                    for _ in 0..8 {
                        timer(std::time::Duration::from_secs(2)).await;
                        if let Ok(Ok(keys)) = blocking(list_ssh_keys).await {
                            let running = keys.agent_running;
                            self.keys.set(Some(keys));
                            if running {
                                self.busy.set(false);
                                return;
                            }
                        }
                    }
                    self.error
                        .set(Some(nsh_core::t!("errors.ssh.agent.start_failed").into()));
                }
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
            self.busy.set(false);
        });
    }
}

enum KeyUpdateError {
    App(gitwave_core::domain::error::AppError),
    Message(String),
}

impl KeyUpdateError {
    fn into_message(self) -> String {
        match self {
            Self::App(error) => crate::locale::error_message(&error),
            Self::Message(message) => message,
        }
    }
}

fn update_keys(action: KeyAction) -> Result<SshKeyList, KeyUpdateError> {
    match action {
        KeyAction::Refresh => {}
        KeyAction::Add(path) => {
            let path = std::path::absolute(expand_tilde(&path))
                .map_err(|error| KeyUpdateError::Message(error.to_string()))?;
            let path = path.to_str().ok_or_else(|| {
                KeyUpdateError::Message("The key path is invalid Unicode".to_owned())
            })?;
            add_ssh_key(path.to_owned()).map_err(KeyUpdateError::App)?;
        }
        KeyAction::Remove(path) => {
            let path = std::path::absolute(expand_tilde(&path.to_string_lossy()))
                .map_err(|error| KeyUpdateError::Message(error.to_string()))?;
            let path = path.to_str().ok_or_else(|| {
                KeyUpdateError::Message("The key path is invalid Unicode".to_owned())
            })?;
            delete_ssh_key(path.to_owned()).map_err(KeyUpdateError::App)?;
        }
    }
    list_ssh_keys().map_err(KeyUpdateError::App)
}
