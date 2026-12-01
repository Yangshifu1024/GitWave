//! Settings → SSH Keys. Lists identities in ssh-agent and adds, removes, or tests them.
use crate::{history::icon, locale, ui};
use gitwave_core::{
    application::use_cases::{
        add_ssh_key, delete_ssh_key, list_ssh_keys, start_ssh_agent_service, test_ssh_connection,
    },
    infrastructure::ssh::keys::{SshKey, SshKeyList, SshTestResult},
};
use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::*,
    *,
};
use std::{path::Path, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Inline {
    None,
    Add,
    Test,
}

pub(crate) struct Panel {
    keys: Option<SshKeyList>,
    load_error: Option<String>,
    action_error: Option<String>,
    test_result: Option<SshTestResult>,
    inline: Inline,
    path: Entity<InputState>,
    host: Entity<InputState>,
    user: Entity<InputState>,
    busy: bool,
    browsing: bool,
    starting: bool,
    generation: u64,
}

/// Add form or connection test, plus the agent identities Close must keep.
///
/// `keys` is part of this snapshot so closing a failed test can be checked
/// without a window: Close drops the failure and leaves the list in place.
/// It does not ask ssh-add to load a key.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InlineForm {
    inline: Inline,
    action_error: Option<String>,
    test_result: Option<SshTestResult>,
    keys: Option<SshKeyList>,
}

/// Close the add form or a connection test.
///
/// Returns false when nothing is open, so Escape can close Settings.
/// A true result clears the failure text and does not replace `keys`.
fn dismiss_inline_form(form: &mut InlineForm) -> bool {
    if form.inline == Inline::None {
        return false;
    }
    form.inline = Inline::None;
    form.action_error = None;
    form.test_result = None;
    true
}

impl Panel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let path = cx.new(|cx| InputState::new(window, cx).placeholder("~/.ssh/id_ed25519"));
        let host = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("github.com");
            input.set_value("github.com", window, cx);
            input
        });
        let user = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("git");
            input.set_value("git", window, cx);
            input
        });
        cx.subscribe_in(&path, window, |panel, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && panel.inline == Inline::Add {
                panel.add_key(window, cx);
            } else if matches!(event, InputEvent::Change) {
                panel.action_error = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            keys: None,
            load_error: None,
            action_error: None,
            test_result: None,
            inline: Inline::None,
            path,
            host,
            user,
            busy: false,
            browsing: false,
            starting: false,
            generation: 0,
        }
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.begin_load(cx);
    }

    /// Close the inline add or test form. Escape uses this so the settings
    /// dialog itself stays open. A failed connection test is dropped here
    /// and is not an ssh-add; the loaded key list stays as it was.
    pub(crate) fn dismiss_inline(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut form = InlineForm {
            inline: self.inline,
            action_error: self.action_error.take(),
            test_result: self.test_result.take(),
            keys: self.keys.take(),
        };
        let dismissed = dismiss_inline_form(&mut form);
        self.inline = form.inline;
        self.action_error = form.action_error;
        self.test_result = form.test_result;
        self.keys = form.keys;
        if !dismissed {
            return false;
        }
        self.path
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
        true
    }

    fn begin_load(&mut self, cx: &mut Context<Self>) {
        // A service-start attempt will refresh the list itself, even if the
        // user leaves this section and selects it again during UAC or polling.
        if self.starting {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let task = cx.background_executor().spawn(async { list_ssh_keys() });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                match result {
                    Ok(list) => {
                        panel.keys = Some(list);
                        panel.load_error = None;
                    }
                    Err(error) => {
                        panel.keys = None;
                        panel.load_error = Some(locale::app_error(&error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inline = Inline::Add;
        self.test_result = None;
        self.action_error = None;
        self.path.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn show_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inline = Inline::Test;
        self.action_error = None;
        self.path
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.host.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn trimmed(&self, input: &Entity<InputState>, cx: &App) -> String {
        input
            .read(cx)
            .value()
            .trim_matches(locale::web_whitespace)
            .to_owned()
    }

    fn add_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.browsing || self.starting {
            return;
        }
        let path = self.trimmed(&self.path, cx);
        if path.is_empty() {
            return;
        }
        self.busy = true;
        self.action_error = None;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { add_ssh_key(path) });
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            _ = panel.update_in(cx, |panel, window, cx| {
                panel.busy = false;
                match result {
                    Ok(()) => {
                        panel.inline = Inline::None;
                        panel
                            .path
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        panel.begin_load(cx);
                    }
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.browsing {
            return;
        }
        self.browsing = true;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(locale::ssh("actions.addKey").into()),
        });
        cx.spawn_in(window, async move |panel, cx| {
            let selected = picker
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            _ = panel.update_in(cx, |panel, window, cx| {
                panel.browsing = false;
                match selected {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first().and_then(|path| path.to_str()) {
                            panel.action_error = None;
                            let path = path.to_owned();
                            panel.path.update(cx, |input, cx| {
                                input.set_value(path, window, cx);
                            });
                        }
                    }
                    Err(error) => panel.action_error = Some(error),
                    Ok(None) => {}
                }
                panel.path.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_key(&mut self, path: String, cx: &mut Context<Self>) {
        if self.busy || self.starting || path.is_empty() {
            return;
        }
        self.busy = true;
        self.action_error = None;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { delete_ssh_key(path) });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(()) => panel.begin_load(cx),
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let host = self.trimmed(&self.host, cx);
        let user = self.trimmed(&self.user, cx);
        if host.is_empty() || user.is_empty() {
            return;
        }
        self.busy = true;
        self.action_error = None;
        self.test_result = None;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { test_ssh_connection(host, user) });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(result) => panel.test_result = Some(result),
                    Err(error) => panel.action_error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !begin_agent_start(&mut self.starting, self.busy || self.browsing) {
            return;
        }
        self.generation += 1;
        self.action_error = None;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async { start_ssh_agent_service() });
        cx.spawn_in(window, async move |panel, cx| {
            let started = task.await;
            _ = panel.update_in(cx, |panel, window, cx| match started {
                Ok(()) => panel.poll_agent(window, cx),
                Err(error) => {
                    panel.starting = false;
                    panel.action_error = Some(locale::app_error(&error));
                    panel.begin_load(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn poll_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let generation = self.generation;
        cx.notify();
        cx.spawn_in(window, async move |panel, cx| {
            for tries in 1..=8 {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let list = cx
                    .background_executor()
                    .spawn(async { list_ssh_keys() })
                    .await;
                let stop = panel.update(cx, |panel, cx| {
                    if panel.generation != generation {
                        return true;
                    }
                    let running = match list {
                        Ok(list) => {
                            let running = list.agent_running;
                            panel.keys = Some(list);
                            panel.load_error = None;
                            running
                        }
                        Err(error) => {
                            panel.load_error = Some(locale::app_error(&error));
                            false
                        }
                    };
                    if poll_should_stop(running, tries) {
                        panel.starting = false;
                        if !running {
                            panel.action_error = Some(locale::ssh("agentDown.retryHint").into());
                        }
                        cx.notify();
                        true
                    } else {
                        cx.notify();
                        false
                    }
                });
                if stop.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }
}

fn begin_agent_start(starting: &mut bool, busy: bool) -> bool {
    !busy && !std::mem::replace(starting, true)
}

pub(crate) fn poll_should_stop(agent_running: bool, tries: u32) -> bool {
    agent_running || tries >= 8
}

pub(crate) fn key_label(key: &SshKey) -> String {
    let path = key.path.to_string_lossy();
    if !path.is_empty() {
        path.into_owned()
    } else if !key.comment.is_empty() {
        key.comment.clone()
    } else {
        key.fingerprint.clone()
    }
}

fn can_remove(path: &Path) -> bool {
    !path.as_os_str().is_empty()
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.layout(cx)
    }
}

impl Panel {
    fn layout(&self, cx: &mut Context<Self>) -> AnyElement {
        let path_ready = !self.starting && !self.trimmed(&self.path, cx).is_empty();
        let test_ready =
            !self.trimmed(&self.host, cx).is_empty() && !self.trimmed(&self.user, cx).is_empty();
        let form = match self.inline {
            Inline::Add => Some(self.add_form(path_ready, cx)),
            Inline::Test => Some(self.test_form(test_ready, cx)),
            Inline::None => None,
        };
        div()
            .id("ssh-keys")
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(icon_action(
                        "test-ssh-connection",
                        locale::ssh("actions.testConnection"),
                        "wifi",
                        !self.busy,
                        cx.listener(|panel, _, window, cx| panel.show_test(window, cx)),
                    ))
                    .child(icon_action(
                        "add-ssh-key",
                        locale::ssh("actions.addKey"),
                        "plus",
                        !self.busy && !self.starting,
                        cx.listener(|panel, _, window, cx| panel.show_add(window, cx)),
                    )),
            )
            .when_some(form, |body, form| body.child(form))
            .child(self.list(cx))
            .into_any_element()
    }
}

impl Panel {
    fn add_form(&self, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(12.))
            .bg(rgb(crate::palette::canvas()))
            .child(locale::ssh("add.keyPath"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.path)
                                .disabled(self.busy)
                                .aria_label(locale::ssh("add.keyPath")),
                        ),
                    )
                    .child(
                        gpui_kit::base::Button::new("browse-ssh-key")
                            .disabled(self.busy || self.browsing)
                            .accessibility_label(locale::label("Browse for file", "浏览文件"))
                            .size(px(30.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("folder-open", 14.))
                            .on_click(cx.listener(|panel, _, window, cx| panel.browse(window, cx))),
                    ),
            )
            .child(hint(locale::ssh("add.hint")))
            .when_some(self.action_error.clone(), |form, error| {
                form.child(alert("ssh-add-error", error))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button(
                        cx,
                        locale::ssh("actions.cancel"),
                        !self.busy,
                        cx.listener(|panel, _, window, cx| {
                            panel.dismiss_inline(window, cx);
                        }),
                    ))
                    .child(ui::primary(
                        cx,
                        ui::button(
                            cx,
                            locale::ssh("actions.add"),
                            ready && !self.busy && !self.browsing,
                            cx.listener(|panel, _, window, cx| panel.add_key(window, cx)),
                        ),
                    )),
            )
            .into_any_element()
    }

    fn test_form(&self, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(crate::palette::border_default()))
            .child(locale::ssh("test.host"))
            .child(
                Input::new(&self.host)
                    .disabled(self.busy)
                    .aria_label(locale::ssh("test.host")),
            )
            .child(locale::ssh("test.user"))
            .child(
                Input::new(&self.user)
                    .disabled(self.busy)
                    .aria_label(locale::ssh("test.user")),
            )
            .when_some(self.action_error.clone(), |form, error| {
                form.child(alert("ssh-test-error", error))
            })
            .when_some(self.test_result.clone(), |form, result| {
                let heading = if result.success {
                    locale::ssh("test.success")
                } else {
                    locale::ssh("test.failed")
                };
                form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_3()
                        .rounded(px(8.))
                        .bg(if result.success {
                            rgb(0xe5f6ea)
                        } else {
                            // Web `bg-danger/10`. Light danger does not change
                            // with Tide; the wash does, because it sits on the
                            // dialog surface.
                            rgb(0xff383c).opacity(0.1)
                        })
                        .child(div().font_weight(FontWeight::MEDIUM).child(heading))
                        .child(
                            div()
                                .font_family("Roboto Mono")
                                .text_size(px(12.))
                                .child(result.message),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(ui::button(
                        cx,
                        if self.busy {
                            locale::ssh("test.testing")
                        } else {
                            locale::ssh("test.run")
                        },
                        ready && !self.busy,
                        cx.listener(|panel, _, _, cx| panel.run_test(cx)),
                    ))
                    .child(ui::button(
                        cx,
                        locale::ssh("actions.close"),
                        !self.busy,
                        cx.listener(|panel, _, window, cx| {
                            panel.dismiss_inline(window, cx);
                        }),
                    )),
            )
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = &self.load_error {
            return alert(
                "ssh-load-error",
                locale::ssh("loadFailed").replace("{{message}}", error),
            )
            .into_any_element();
        }
        let Some(list) = &self.keys else {
            return hint(locale::ssh("loading")).into_any_element();
        };
        if !list.agent_running {
            let error = if self.inline == Inline::None {
                self.action_error.clone()
            } else {
                None
            };
            return div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .py_4()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(locale::ssh("agentDown.title")),
                )
                .child(description(locale::ssh("agentDown.description")))
                .when(cfg!(target_os = "windows"), |body| {
                    body.child(ui::button(
                        cx,
                        if self.starting {
                            locale::ssh("agentDown.starting")
                        } else {
                            locale::ssh("agentDown.startButton")
                        },
                        !self.starting && !self.busy && !self.browsing,
                        cx.listener(|panel, _, window, cx| panel.start_agent(window, cx)),
                    ))
                })
                .when_some(error, |body, error| {
                    body.child(alert("ssh-agent-error", error))
                })
                .into_any_element();
        }
        if list.keys.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap_1()
                .py_4()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(locale::ssh("empty.title")),
                )
                .child(description(locale::ssh("empty.description")))
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .children(list.keys.iter().enumerate().map(|(index, key)| {
                let label = key_label(key);
                let path = key.path.to_string_lossy().into_owned();
                let removable = can_remove(&key.path);
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(icon("key", 14.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .font_family("Roboto Mono")
                                    .text_size(px(12.))
                                    .child(label),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family("Roboto Mono")
                                    .text_size(px(12.))
                                    .text_color(rgb(crate::palette::text_muted()))
                                    .child(key.fingerprint.clone()),
                            ),
                    )
                    .child(
                        gpui_kit::base::Button::new(("remove-ssh-key", index))
                            .disabled(self.busy || self.starting || !removable)
                            .accessibility_label(
                                locale::ssh("removeKey").replace("{{path}}", &path),
                            )
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("trash", 13.))
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.remove_key(path.clone(), cx);
                            })),
                    )
            }))
            .into_any_element()
    }
}

fn icon_action(
    id: &'static str,
    label: &'static str,
    glyph: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(id)
        .disabled(!enabled)
        .accessibility_label(label)
        .size(px(28.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .hover(|button| button.bg(rgb(crate::palette::secondary())))
        .when(!enabled, |button| button.opacity(0.45))
        .child(icon(glyph, 14.))
        .on_click(on_click)
}

fn hint(text: impl Into<SharedString>) -> Div {
    note(text, crate::palette::text_muted())
}

fn description(text: impl Into<SharedString>) -> Div {
    note(text, crate::palette::text_secondary())
}

fn note(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(color))
        .child(text.into())
}

fn alert(id: &'static str, text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Alert)
        .text_size(px(12.))
        .text_color(rgb(0xc23d43))
        .child(text.into())
}

#[cfg(test)]
#[path = "ssh_keys_tests.rs"]
mod tests;
