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
    infrastructure::git::remote::{RemoteInfo, add_remote, edit_remote, remove_remote_checked},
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
    entries: MenuEntries,
    trigger: Option<FocusHandle>,
}

enum MenuEntries {
    Header(context_menu::Menu<1>),
    Row(context_menu::Menu<3>, RemoteInfo),
}

#[derive(Clone, Copy)]
enum Action {
    Add,
    Fetch,
    Edit,
    Remove,
}

impl Action {
    fn item(self, enabled: bool) -> context_menu::Item<Self> {
        let (label, icon) = match self {
            Self::Add => (text("actions.add"), "plus"),
            Self::Fetch => (text("actions.fetch"), "download"),
            Self::Edit => (text("actions.edit"), "pencil"),
            Self::Remove => (locale::common("remove"), "trash-2"),
        };
        let remove = matches!(self, Self::Remove);
        context_menu::Item {
            action: self,
            label: label.into(),
            icon,
            enabled,
            dangerous: remove,
            disabled_hint: None,
            separator_before: remove,
        }
    }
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
                if entries.is_empty() {
                    self.expanded = false;
                } else if entries.len() > 1 && self.entries.len() <= 1 {
                    self.expanded = true;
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
        let entries = match remote {
            Some(remote) => {
                MenuEntries::Row(context_menu::Menu::open(event.position, window, cx), remote)
            }
            None => MenuEntries::Header(context_menu::Menu::with_layout(
                event.position,
                context_menu::MenuLayout::Context,
                window,
                cx,
            )),
        };
        self.menu = Some(RemoteMenu { entries, trigger });
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn render_menu(&self, panel: WeakEntity<Self>, cx: &App) -> Option<AnyElement> {
        let entries = &self.menu.as_ref()?.entries;
        let close = panel.clone();
        let dismiss = move |window: &mut Window, cx: &mut App| {
            _ = close.update(cx, |panel, cx| panel.close_menu(window, cx));
        };
        let apply = move |action: Action, window: &mut Window, cx: &mut App| {
            let Some(panel) = panel.upgrade() else { return };
            let request = panel.update(cx, |panel, cx| {
                let remote = match &panel.menu.as_ref()?.entries {
                    MenuEntries::Header(_) => None,
                    MenuEntries::Row(_, remote) => Some(remote.clone()),
                };
                panel.close_menu(window, cx);
                Some((panel.target.clone(), panel.owner.clone(), remote))
            });
            let Some((target, owner, remote)) = request else {
                return;
            };
            let Some(active) = owner.upgrade().filter(|owner| owner.read(cx).is_active()) else {
                return;
            };
            if window.has_active_dialog(cx) {
                return;
            }
            let mode = match (action, remote) {
                (Action::Add, None) => FormMode::Add,
                (Action::Edit, Some(remote)) => FormMode::Edit(remote),
                (Action::Remove, Some(remote)) => FormMode::Remove(remote),
                (Action::Fetch, Some(remote)) => {
                    active.update(cx, |view, cx| view.fetch_remote(remote.name, window, cx));
                    return;
                }
                _ => return,
            };
            open_form(target, owner, mode, window, cx);
        };
        Some(match entries {
            MenuEntries::Header(menu) => menu.render(
                "remote-menu",
                text("title").into(),
                [Action::Add.item(true)],
                dismiss,
                apply,
            ),
            MenuEntries::Row(menu, remote) => {
                let enabled = !status::is_sync_busy(cx);
                menu.render(
                    "remote-menu",
                    remote.name.clone().into(),
                    [
                        Action::Fetch.item(enabled),
                        Action::Edit.item(enabled),
                        Action::Remove.item(enabled),
                    ],
                    dismiss,
                    apply,
                )
            }
        })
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
                                        .text_color(rgb(crate::palette::text_secondary()))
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

enum FormMode {
    Add,
    Edit(RemoteInfo),
    Remove(RemoteInfo),
}

fn open_form(
    target: Repository,
    owner: WeakEntity<RepoView>,
    mode: FormMode,
    window: &mut Window,
    cx: &mut App,
) {
    let (kind, title, autofocus) = match mode {
        FormMode::Add => (
            FormKind::Fields(Fields::new(None, window, cx)),
            text("add.title").to_owned(),
            true,
        ),
        FormMode::Edit(original) => {
            let title = text("edit.title").replace("{{name}}", &original.name);
            (
                FormKind::Fields(Fields::new(Some(original), window, cx)),
                title,
                false,
            )
        }
        FormMode::Remove(original) => {
            let title = text("delete.title").replace("{{name}}", &original.name);
            (FormKind::Remove(original), title, false)
        }
    };
    let focus = match &kind {
        FormKind::Fields(fields) if autofocus => Some(fields.name.read(cx).focus_handle(cx)),
        _ => None,
    };
    let form = cx.new(|cx| {
        if let FormKind::Fields(fields) = &kind {
            let push = fields.edit.as_ref().map(|edit| &edit.push);
            for input in [&fields.name, &fields.url].into_iter().chain(push) {
                cx.subscribe_in(
                    input,
                    window,
                    |form: &mut Form, input, event, window, cx| match event {
                        InputEvent::PressEnter { .. }
                            if matches!(&form.kind, FormKind::Fields(fields)
                                if fields.edit.is_none() && *input == fields.url) =>
                        {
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
        }
        Form {
            target,
            owner,
            kind,
            submitting: false,
            closed: false,
            error: None,
        }
    });

    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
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
            cx,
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
                        .bg(rgb(crate::palette::secondary()))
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

struct Fields {
    name: Entity<InputState>,
    name_placeholder: &'static str,
    url: Entity<InputState>,
    url_placeholder: &'static str,
    edit: Option<Edit>,
}

impl Fields {
    fn new(remote: Option<RemoteInfo>, window: &mut Window, cx: &mut App) -> Self {
        let (name_placeholder, url_placeholder) = if remote.is_some() {
            (text("edit.namePlaceholder"), text("edit.fetchPlaceholder"))
        } else {
            (text("add.namePlaceholder"), text("add.urlPlaceholder"))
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
        Self {
            name,
            name_placeholder,
            url,
            url_placeholder,
            edit,
        }
    }

    fn filled(&self, cx: &App) -> bool {
        [&self.name, &self.url].into_iter().all(|input| {
            !input
                .read(cx)
                .value()
                .trim_matches(locale::web_whitespace)
                .is_empty()
        })
    }

    fn submission(&self, cx: &App) -> Option<Submission> {
        let name = self
            .name
            .read(cx)
            .value()
            .trim_matches(locale::web_whitespace)
            .to_owned();
        let url = self.url.read(cx).value();
        let trimmed_url = url.trim_matches(locale::web_whitespace);
        if name.is_empty() || trimmed_url.is_empty() {
            return None;
        }
        let Some(edit) = &self.edit else {
            return Some(Submission::Add {
                name,
                url: trimmed_url.to_owned(),
            });
        };
        let fetch = if edit.prefilled_fetch == url {
            edit.original
                .fetch_url
                .clone()
                .unwrap_or_else(|| trimmed_url.to_owned())
        } else {
            trimmed_url.to_owned()
        };
        let push = edit.push.read(cx).value();
        let push = if edit.prefilled_push == push {
            edit.original.push_url.clone()
        } else {
            let trimmed = push.trim_matches(locale::web_whitespace);
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        };
        Some(Submission::Edit {
            original: edit.original.clone(),
            name,
            fetch,
            push,
        })
    }
}

enum FormKind {
    Fields(Fields),
    Remove(RemoteInfo),
}

enum Submission {
    Add {
        name: String,
        url: String,
    },
    Edit {
        original: RemoteInfo,
        name: String,
        fetch: String,
        push: Option<String>,
    },
    Remove(RemoteInfo),
}

struct Form {
    target: Repository,
    owner: WeakEntity<RepoView>,
    kind: FormKind,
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
        if self.submitting || self.closed {
            return;
        }
        let submission = match &self.kind {
            FormKind::Fields(fields) => fields.submission(cx),
            FormKind::Remove(original) => Some(Submission::Remove(original.clone())),
        };
        let Some(submission) = submission else { return };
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
        let (label, name, refresh_refs) = match &submission {
            Submission::Add { name, .. } => ("added", name, false),
            Submission::Edit { original, name, .. } => {
                ("updated", &original.name, original.name != *name)
            }
            Submission::Remove(original) => ("removed", &original.name, true),
        };
        let label = text(label).replace("{{name}}", name);
        let write = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            match submission {
                Submission::Add { name, url } => add_remote(&repo, &name, &url),
                Submission::Edit {
                    original,
                    name,
                    fetch,
                    push,
                } => edit_remote(&repo, &original, &name, &fetch, push.as_deref()),
                Submission::Remove(original) => remove_remote_checked(&repo, &original),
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
        let (content, button, enabled) = match &self.kind {
            FormKind::Fields(fields) => (
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        Input::new(&fields.name)
                            .aria_label(fields.name_placeholder)
                            .disabled(self.submitting),
                    )
                    .child(
                        Input::new(&fields.url)
                            .aria_label(fields.url_placeholder)
                            .disabled(self.submitting),
                    )
                    .when_some(fields.edit.as_ref(), |form, edit| {
                        form.child(
                            Input::new(&edit.push)
                                .aria_label(text("edit.pushPlaceholder"))
                                .disabled(self.submitting),
                        )
                    }),
                if fields.edit.is_some() { "save" } else { "add" },
                fields.filled(cx),
            ),
            FormKind::Remove(_) => (
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(text("delete.description")),
                "remove",
                true,
            ),
        };
        let confirm = ui::button(
            cx,
            locale::common(button),
            enabled && !self.submitting,
            cx.listener(|form, _, window, cx| form.submit(window, cx)),
        );
        let confirm = if matches!(self.kind, FormKind::Remove(_)) {
            ui::danger(cx, confirm)
        } else {
            ui::primary(cx, confirm)
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(content)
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
                    cx,
                    locale::common("cancel"),
                    !self.submitting,
                    cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                ),
                confirm,
            ))
    }
}
