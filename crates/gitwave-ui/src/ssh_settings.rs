use std::path::PathBuf;

use gitwave_core::application::{add_ssh_key, delete_ssh_key, list_ssh_keys, test_ssh_connection};
use gitwave_core::infrastructure::ssh::keys::{SshKeyList, SshTestResult, expand_tilde};
use nsh_base::button;
use nsh_core::{
    element::{input, pick_paths},
    file_dialog::OpenDialog,
    prelude::*,
};

use crate::ui;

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
            .gap_3()
            .child(text(|| nsh_core::t!("settings.sections.ssh")))
            .child(dynamic(move || self.error.get().map(text)))
            .child(dynamic(move || {
                self.keys.with(|keys| {
                    let message = match keys {
                        Some(keys) if !keys.agent_running => Some("ssh.agentDown.title"),
                        Some(keys) if keys.keys.is_empty() => Some("ssh.empty.title"),
                        None if self.busy.get() => Some("ssh.loading"),
                        _ => None,
                    };
                    message.map(|key| text(move || nsh_core::t!(key)))
                })
            }))
            .child(dynamic(move || {
                self.keys
                    .with(|keys| keys.as_ref().is_some_and(|keys| !keys.keys.is_empty()))
                    .then(|| self.key_list())
            }))
            .child(dynamic(move || {
                (self.form.with(Option::is_none)
                    && self
                        .keys
                        .with(|keys| keys.as_ref().is_some_and(|keys| !keys.agent_running)))
                .then(|| self.agent_help())
            }))
            .child(dynamic(move || match self.form.get() {
                Some(Form::Add) => Some(self.add_form().into_element()),
                Some(Form::Test) => Some(self.test_form().into_element()),
                None => None,
            }))
            .child(dynamic(move || {
                self.result.get().map(|result| {
                    view()
                        .gap_2()
                        .child(text(move || {
                            if result.success {
                                nsh_core::t!("ssh.test.success")
                            } else {
                                nsh_core::t!("ssh.test.failed")
                            }
                        }))
                        .child(text(result.message).select_text())
                })
            }))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(
                        button()
                            .child(text(|| nsh_core::t!("ssh.actions.addKey")))
                            .disabled(move || self.busy() || !self.agent_running())
                            .on_press(move || self.show_form(Form::Add)),
                    )
                    .child(
                        button()
                            .child(text(|| nsh_core::t!("ssh.actions.testConnection")))
                            .disabled(self.busy)
                            .on_press(move || self.show_form(Form::Test)),
                    )
                    .child(
                        button()
                            .child(text(|| nsh_core::t!("common.refresh")))
                            .disabled(self.busy)
                            .on_press(move || self.run(KeyAction::Refresh)),
                    ),
            )
    }

    fn agent_running(self) -> bool {
        self.keys
            .with(|keys| keys.as_ref().is_some_and(|keys| keys.agent_running))
    }

    fn agent_help(self) -> AnyElement {
        #[cfg(target_os = "windows")]
        {
            button()
                .child(text(|| nsh_core::t!("ssh.agentDown.startButton")))
                .disabled(self.busy)
                .on_press(move || self.start_agent())
                .into_element()
        }
        #[cfg(not(target_os = "windows"))]
        {
            text(|| nsh_core::t!("ssh.agentDown.description")).into_element()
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
                key.map_or_else(view, |key| {
                    let path = key.path;
                    let can_unload = !path.as_os_str().is_empty();
                    let name = if !can_unload {
                        key.comment
                    } else {
                        path.display().to_string()
                    };
                    view()
                        .h(px(50.0))
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(text(name).truncate())
                                .child(text(key.fingerprint).truncate().select_text()),
                        )
                        .child(
                            button()
                                .child(text(|| nsh_core::t!("ssh.actions.unload")))
                                .disabled(move || self.busy() || !can_unload)
                                .on_press(move || self.run(KeyAction::Remove(path.clone()))),
                        )
                })
            },
        )
        .estimated_item_size(px(50.0))
        .h(move || {
            px(self
                .keys
                .with(|keys| keys.as_ref().map_or(0, |keys| keys.keys.len().min(4)) as f32 * 50.0))
        })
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
        view()
            .gap_2()
            .child(
                input()
                    .label(|| nsh_core::t!("ssh.add.keyPath"))
                    .placeholder(|| nsh_core::t!("ssh.add.keyPath"))
                    .value(self.path)
                    .readonly(self.busy)
                    .on_change(move |value: &str| self.path.set(value.to_owned())),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(
                        button()
                            .child(text(|| nsh_core::t!("common.browse")))
                            .disabled(self.busy)
                            .on_press(move || self.browse()),
                    )
                    .child(
                        button()
                            .child(text(|| nsh_core::t!("ssh.actions.add")))
                            .disabled(move || {
                                self.busy() || self.path.with(|path| path.trim().is_empty())
                            })
                            .on_press(move || self.run(KeyAction::Add(self.path.get_untracked()))),
                    )
                    .child(self.cancel_button()),
            )
    }

    fn test_form(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(
                input()
                    .label(|| nsh_core::t!("ssh.test.host"))
                    .placeholder(|| nsh_core::t!("ssh.test.host"))
                    .value(self.host)
                    .readonly(self.busy)
                    .on_change(move |value: &str| self.host.set(value.to_owned())),
            )
            .child(
                input()
                    .label(|| nsh_core::t!("ssh.test.user"))
                    .placeholder(|| nsh_core::t!("ssh.test.user"))
                    .value(self.user)
                    .readonly(self.busy)
                    .on_change(move |value: &str| self.user.set(value.to_owned())),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(
                        button()
                            .child(text(|| nsh_core::t!("ssh.test.run")))
                            .disabled(move || {
                                self.busy()
                                    || self.host.with(|host| host.trim().is_empty())
                                    || self.user.with(|user| user.trim().is_empty())
                            })
                            .on_press(move || self.test()),
                    )
                    .child(self.cancel_button()),
            )
    }

    fn cancel_button(self) -> impl IntoElement {
        button()
            .child(text(|| nsh_core::t!("common.cancel")))
            .disabled(self.busy)
            .on_press(move || {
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
                Ok(Err(error)) => self.error.set(Some(error.into())),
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
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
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
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
            self.busy.set(false);
        });
    }
}

fn update_keys(action: KeyAction) -> Result<SshKeyList, String> {
    match action {
        KeyAction::Refresh => {}
        KeyAction::Add(path) => {
            let path =
                std::path::absolute(expand_tilde(&path)).map_err(|error| error.to_string())?;
            let path = path
                .to_str()
                .ok_or_else(|| "The key path is invalid Unicode".to_owned())?;
            add_ssh_key(path.to_owned()).map_err(|error| error.to_string())?;
        }
        KeyAction::Remove(path) => {
            let path = std::path::absolute(expand_tilde(&path.to_string_lossy()))
                .map_err(|error| error.to_string())?;
            let path = path
                .to_str()
                .ok_or_else(|| "The key path is invalid Unicode".to_owned())?;
            delete_ssh_key(path.to_owned()).map_err(|error| error.to_string())?;
        }
    }
    list_ssh_keys().map_err(|error| error.to_string())
}
