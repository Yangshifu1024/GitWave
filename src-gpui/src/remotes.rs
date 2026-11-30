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
    infrastructure::git::remote::{RemoteInfo, add_remote},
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
    menu: Option<(context_menu::Menu<1>, Option<FocusHandle>)>,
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
        if let Some((_, focus)) = self.menu.take() {
            if let Some(focus) = focus.filter(|focus| focus.is_rendered(window)) {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn render_menu(&self, panel: WeakEntity<Self>) -> Option<AnyElement> {
        let (menu, _) = self.menu.as_ref()?;
        let close = panel.clone();
        Some(menu.render(
            "remote-header-menu",
            text("title").into(),
            [context_menu::Item {
                action: (),
                label: text("actions.add").into(),
                icon: "plus",
                enabled: true,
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
                    open_add(target, owner, window, cx);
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
                    if !window.has_active_dialog(cx) {
                        let focus = window.focused(cx);
                        panel.menu = Some((
                            context_menu::Menu::with_layout(
                                event.position,
                                context_menu::MenuLayout::Context,
                                window,
                                cx,
                            ),
                            focus,
                        ));
                        window.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            ))
            .when_some(self.error.clone(), |section, error| {
                section.child(div().px_3().text_color(rgb(0xc23d43)).child(error))
            })
            .when(self.expanded, |section| {
                section.children(self.entries.iter().map(|entry| {
                    div()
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

fn open_add(target: Repository, owner: WeakEntity<RepoView>, window: &mut Window, cx: &mut App) {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(text("add.namePlaceholder")));
    let url = cx.new(|cx| InputState::new(window, cx).placeholder(text("add.urlPlaceholder")));
    let focus = name.read(cx).focus_handle(cx);
    let form = cx.new(|cx| {
        for input in [&name, &url] {
            cx.subscribe_in(
                input,
                window,
                |form: &mut Add, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } if *input == form.url => form.submit(window, cx),
                    InputEvent::Change => {
                        form.error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
        }
        Add {
            target,
            owner,
            name,
            url,
            submitting: false,
            closed: false,
            error: None,
        }
    });

    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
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
            text("add.title"),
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
                        .id("add-remote-title")
                        .role(Role::Heading)
                        .child(text("add.title")),
                )
                .child(
                    gpui_kit::base::Button::new("close-add-remote")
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

struct Add {
    target: Repository,
    owner: WeakEntity<RepoView>,
    name: Entity<InputState>,
    url: Entity<InputState>,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

impl Add {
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
        let url = self
            .url
            .read(cx)
            .value()
            .trim_matches(locale::web_whitespace)
            .to_owned();
        if self.submitting || self.closed || name.is_empty() || url.is_empty() {
            return;
        }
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
        let label = text("added").replace("{{name}}", &name);
        let write = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            add_remote(&repo, &name, &url)
        });
        cx.spawn_in(window, async move |form, cx| {
            let result = write.await;
            _ = cx.update(|window, cx| {
                status::end_sync(cx);
                _ = owner.update(cx, |owner, cx| {
                    if owner.is_active() {
                        // The shared Git operation can report a failure after writing config.
                        owner.refresh_remote_config(cx);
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

impl Render for Add {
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
                    .aria_label(text("add.namePlaceholder"))
                    .disabled(self.submitting),
            )
            .child(
                Input::new(&self.url)
                    .aria_label(text("add.urlPlaceholder"))
                    .disabled(self.submitting),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    div()
                        .id("add-remote-error")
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
                    locale::common("add"),
                    filled && !self.submitting,
                    cx.listener(|form, _, window, cx| form.submit(window, cx)),
                )),
            ))
    }
}
