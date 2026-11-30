//! Remote configuration scoped to a repository session.
use crate::{
    context_menu, empty,
    history::{Repository, icon},
    locale,
    repository::RepoView,
    status, ui,
};
use gitwave_core::{
    application::use_cases::selected_repo_path,
    domain::error::Result,
    infrastructure::git::remote::{RemoteInfo, add_remote, edit_remote},
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::cell::Cell;

use locale::remotes as text;

pub(crate) struct Panel {
    target: Repository,
    owner: WeakEntity<RepoView>,
    entries: Vec<RemoteInfo>,
    error: Option<String>,
    expanded: bool,
    menu: Option<RemoteMenu>,
}

struct RemoteMenu {
    menu: context_menu::Menu<1>,
    trigger: Option<FocusHandle>,
    remote: Option<RemoteInfo>,
}

impl Panel {
    pub(crate) fn new(target: Repository, owner: WeakEntity<RepoView>) -> Self {
        Self {
            target,
            owner,
            entries: Vec::new(),
            error: None,
            expanded: false,
            menu: None,
        }
    }

    pub(crate) fn update_entries(
        &mut self,
        result: Result<Vec<RemoteInfo>>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(entries) => {
                let changed = self.entries != entries || self.error.take().is_some();
                if (entries.len() > 1) != (self.entries.len() > 1) {
                    self.expanded = entries.len() > 1;
                }
                self.entries = entries;
                self.error = None;
                if changed {
                    cx.notify();
                }
            }
            Err(error) => {
                let error = locale::app_error(&error);
                if self.error.as_ref() != Some(&error) {
                    self.error = Some(error);
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn clear_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take() {
            if let Some(focus) = menu.trigger.filter(|focus| focus.is_rendered(window)) {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn open_menu(
        &mut self,
        remote: Option<RemoteInfo>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let trigger = window.focused(cx);
        let layout = if remote.is_some() {
            context_menu::MenuLayout::Labelled
        } else {
            context_menu::MenuLayout::Context
        };
        self.menu = Some(RemoteMenu {
            menu: context_menu::Menu::with_layout(event.position, layout, window, cx),
            trigger,
            remote,
        });
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn render_menu(&self, panel: WeakEntity<Self>, cx: &App) -> Option<AnyElement> {
        let RemoteMenu { menu, remote, .. } = self.menu.as_ref()?;
        let close = panel.clone();
        let title = remote
            .as_ref()
            .map_or_else(|| text("title").to_owned(), |remote| remote.name.clone());
        let (label, icon) = if remote.is_some() {
            (text("actions.edit"), "pencil")
        } else {
            (text("actions.add"), "plus")
        };
        let remote = remote.clone();
        Some(menu.render(
            "remote-menu",
            title.into(),
            [context_menu::Item {
                action: (),
                label: label.into(),
                icon,
                enabled: remote.is_none() || !status::is_sync_busy(cx),
                dangerous: false,
                disabled_hint: None,
                separator_before: false,
            }],
            move |window, cx| {
                _ = close.update(cx, |panel, cx| panel.close_menu(window, cx));
            },
            move |(), window, cx| {
                let Some(panel) = panel.upgrade() else { return };
                let (target, owner) = panel.update(cx, |panel, cx| {
                    panel.close_menu(window, cx);
                    (panel.target.clone(), panel.owner.clone())
                });
                if !window.has_active_dialog(cx)
                    && owner
                        .upgrade()
                        .is_some_and(|owner| owner.read(cx).is_active())
                {
                    open_form(target, owner, remote.clone(), window, cx);
                }
            },
        ))
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = if self.entries.is_empty() {
            empty::section_title(text("title"))
        } else {
            empty::disclosure(
                text("title"),
                self.expanded,
                None,
                cx.listener(|panel, _, _, cx| {
                    panel.expanded = !panel.expanded;
                    cx.notify();
                }),
            )
        };
        div()
            .flex()
            .flex_col()
            .child(header.on_mouse_down(
                MouseButton::Right,
                cx.listener(|panel, event: &MouseDownEvent, window, cx| {
                    panel.open_menu(None, event, window, cx);
                }),
            ))
            .when_some(self.error.clone(), |section, error| {
                section.child(div().px_3().text_color(rgb(0xc23d43)).child(error))
            })
            .when(self.expanded, |section| {
                section.children(self.entries.iter().map(|entry| {
                    let remote = entry.clone();
                    div()
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |panel, event, window, cx| {
                                panel.open_menu(Some(remote.clone()), event, window, cx);
                            }),
                        )
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_1()
                        .child(icon("cloud", 13.))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(div().truncate().child(entry.name.clone()))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(rgb(0x55555b))
                                        .child(
                                            entry
                                                .fetch_url
                                                .clone()
                                                .unwrap_or_else(|| text("noUrl").to_owned()),
                                        ),
                                ),
                        )
                }))
            })
    }
}

fn open_form(
    target: Repository,
    owner: WeakEntity<RepoView>,
    remote: Option<RemoteInfo>,
    window: &mut Window,
    cx: &mut App,
) {
    let mode = if remote.is_some() { "edit" } else { "add" };
    let title = text(&format!("{mode}.title")).replace(
        "{{name}}",
        remote.as_ref().map_or("", |remote| remote.name.as_str()),
    );
    let name_placeholder = text(&format!("{mode}.namePlaceholder"));
    let url_placeholder = if remote.is_some() {
        text("edit.fetchPlaceholder")
    } else {
        text("add.urlPlaceholder")
    };
    let mut make_input = |placeholder, value: Option<&str>| {
        cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(placeholder);
            if let Some(value) = value {
                input.set_value(value, window, cx);
            }
            input
        })
    };
    let name = make_input(name_placeholder, remote.as_ref().map(|r| r.name.as_str()));
    let url = make_input(
        url_placeholder,
        remote.as_ref().and_then(|r| r.fetch_url.as_deref()),
    );
    let push = remote
        .as_ref()
        .map(|original| make_input(text("edit.pushPlaceholder"), original.push_url.as_deref()));
    let edit = remote.zip(push).map(|(original, push)| Edit {
        prefilled_fetch: url.read(cx).value(),
        prefilled_push: push.read(cx).value(),
        push,
        original,
    });
    let focus = edit.is_none().then(|| name.read(cx).focus_handle(cx));
    let form = cx.new(|cx| {
        let push = edit.as_ref().map(|edit| &edit.push);
        for input in [&name, &url].into_iter().chain(push) {
            cx.subscribe_in(
                input,
                window,
                |form: &mut Form, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } if form.edit.is_none() && *input == form.url => {
                        form.submit(window, cx)
                    }
                    InputEvent::Change => {
                        form.error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
        }
        Form {
            target,
            owner,
            name,
            name_placeholder,
            url,
            url_placeholder,
            edit,
            submitting: false,
            closed: false,
            error: None,
        }
    });

    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false)
            && let Some(focus) = &focus
        {
            focus.focus(window, cx);
        }
        let busy = form.read(cx).submitting;
        let cancel = form.clone();
        let closed = form.clone();
        let close = form.clone();
        ui::dialog_surface(
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).submitting)
                .on_close(move |_, _, cx| closed.update(cx, |form, _| form.closed = true)),
            window,
            title.clone(),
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
                        .id("remote-form-title")
                        .role(Role::Heading)
                        .child(title.clone()),
                )
                .child(
                    gpui_kit::base::Button::new("close-remote-form")
                        .disabled(busy)
                        .accessibility_label(locale::commit_message("action", "close"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(0xdfdfdf))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("x", 14.))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |form, cx| form.cancel(window, cx))
                        }),
                ),
        )
    });
}

struct Edit {
    push: Entity<InputState>,
    original: RemoteInfo,
    prefilled_fetch: SharedString,
    prefilled_push: SharedString,
}

struct Form {
    target: Repository,
    owner: WeakEntity<RepoView>,
    name: Entity<InputState>,
    name_placeholder: &'static str,
    url: Entity<InputState>,
    url_placeholder: &'static str,
    edit: Option<Edit>,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

impl Form {
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.submitting && !self.closed {
            self.closed = true;
            window.close_dialog(cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .name
            .read(cx)
            .value()
            .trim_matches(locale::web_whitespace)
            .to_owned();
        let url = self.url.read(cx).value();
        let trimmed_url = url.trim_matches(locale::web_whitespace);
        if self.submitting || self.closed || name.is_empty() || trimmed_url.is_empty() {
            return;
        }
        let url = self
            .edit
            .as_ref()
            .filter(|edit| edit.prefilled_fetch == url)
            .and_then(|edit| edit.original.fetch_url.clone())
            .unwrap_or_else(|| trimmed_url.to_owned());
        if !status::begin_quiet_write(cx) {
            self.error = Some(
                locale::label(
                    "Wait for the current Git operation to finish, then retry.",
                    "请等待当前 Git 操作完成后重试。",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let target = self.target.clone();
        let owner = self.owner.clone();
        let edit = self.edit.as_ref().map(|edit| {
            let push = edit.push.read(cx).value();
            let push = if edit.prefilled_push == push {
                edit.original.push_url.clone()
            } else {
                let trimmed = push.trim_matches(locale::web_whitespace);
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            };
            (edit.original.clone(), push)
        });
        let refresh_refs = edit.as_ref().is_some_and(|(remote, _)| remote.name != name);
        let label = match &edit {
            Some((original, _)) => text("updated").replace("{{name}}", &original.name),
            None => text("added").replace("{{name}}", &name),
        };
        let write = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            match edit {
                Some((original, push)) => {
                    edit_remote(&repo, &original, &name, &url, push.as_deref())
                }
                None => add_remote(&repo, &name, &url),
            }
        });
        cx.spawn_in(window, async move |form, cx| {
            let result = write.await;
            _ = cx.update(|window, cx| {
                status::end_sync(cx);
                _ = owner.update(cx, |owner, cx| {
                    if owner.is_active() {
                        // The shared Git operation can report a failure after writing config.
                        owner.refresh_remote_config(refresh_refs, cx);
                        if result.is_ok() {
                            status::notice(label, true, cx);
                        }
                    }
                });
                _ = form.update(cx, |form, cx| {
                    form.submitting = false;
                    match result {
                        Ok(()) => form.cancel(window, cx),
                        Err(error) => {
                            form.error = Some(locale::app_error(&error));
                            cx.notify();
                        }
                    }
                });
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filled = [&self.name, &self.url].into_iter().all(|input| {
            !input
                .read(cx)
                .value()
                .trim_matches(locale::web_whitespace)
                .is_empty()
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                Input::new(&self.name)
                    .aria_label(self.name_placeholder)
                    .disabled(self.submitting),
            )
            .child(
                Input::new(&self.url)
                    .aria_label(self.url_placeholder)
                    .disabled(self.submitting),
            )
            .when_some(self.edit.as_ref(), |form, edit| {
                form.child(
                    Input::new(&edit.push)
                        .aria_label(text("edit.pushPlaceholder"))
                        .disabled(self.submitting),
                )
            })
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    div()
                        .id("remote-form-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error),
                )
            })
            .child(ui::ref_dialog_footer(
                ui::button(
                    locale::common("cancel"),
                    !self.submitting,
                    cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                ),
                ui::primary(ui::button(
                    locale::common(if self.edit.is_some() { "save" } else { "add" }),
                    filled && !self.submitting,
                    cx.listener(|form, _, window, cx| form.submit(window, cx)),
                )),
            ))
    }
}
