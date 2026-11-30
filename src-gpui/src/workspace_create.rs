//! Creation of a Workspace in the private native profile.
use crate::{Workbench, locale, ui};
use gitwave_core::application::{AppContext, create_workspace};
use gpui_kit::{
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::*,
    *,
};
use std::cell::Cell;

actions!(workspace_create, [NewWorkspace]);

pub(crate) fn menu_title() -> &'static str {
    locale::menu("menus.workspace")
}

fn item_label() -> &'static str {
    locale::menu("workspace.new.label")
}

pub(crate) fn native_menu(cx: &App) {
    let mut menus: Vec<_> = cx
        .get_menus()
        .unwrap_or_default()
        .into_iter()
        .map(platform_menu)
        .collect();
    if menus.is_empty() {
        menus.push(Menu::new("GitWave"));
    }
    menus.push(Menu::new(menu_title()).items([MenuItem::action(item_label(), NewWorkspace)]));
    cx.set_menus(menus);
}

fn platform_menu(menu: OwnedMenu) -> Menu {
    Menu {
        name: menu.name,
        disabled: menu.disabled,
        items: menu
            .items
            .into_iter()
            .map(|item| match item {
                OwnedMenuItem::Separator => MenuItem::Separator,
                OwnedMenuItem::Submenu(menu) => MenuItem::Submenu(platform_menu(menu)),
                OwnedMenuItem::SystemMenu(menu) => MenuItem::os_submenu(menu.name, menu.menu_type),
                OwnedMenuItem::Action {
                    name,
                    action,
                    os_action,
                    checked,
                    disabled,
                } => MenuItem::Action {
                    name: name.into(),
                    action,
                    os_action,
                    checked,
                    disabled,
                },
            })
            .collect(),
    }
}

pub(crate) fn menu(focus: &FocusHandle) -> impl IntoElement + use<> {
    let focus = focus.clone();
    Button::new("workspace-application-menu")
        .small()
        .ghost()
        .track_focus(&focus)
        .label(menu_title())
        .dropdown_menu(move |menu, _, _| {
            menu.action_context(focus.clone())
                .item(PopupMenuItem::new(item_label()).action(Box::new(NewWorkspace)))
        })
}

pub(crate) fn open(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) || !owner.read(cx).catalog.editable {
        return;
    }
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));
    let core = owner.read(cx).catalog.context.clone();
    let form = cx.new(|cx| Form::new(core, owner.downgrade(), window, cx));
    let focus = form.read(cx).input.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let idle = !form.read(cx).busy;
        let cancel = form.clone();
        let closed = form.clone();
        let close = form.clone();
        let title = locale::commit_message("workspace", "createTitle");
        ui::dialog_surface(
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).busy)
                .on_close(move |_, _, cx| {
                    closed.update(cx, |form, _| form.closed = true);
                }),
            window,
            title,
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
                        .id("new-workspace-heading")
                        .role(Role::Heading)
                        .child(title),
                )
                .child(
                    gpui_kit::base::Button::new("close-new-workspace")
                        .disabled(!idle)
                        .accessibility_label(locale::label("Close", "关闭"))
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
}

struct Form {
    owner: WeakEntity<Workbench>,
    core: AppContext,
    input: Entity<InputState>,
    busy: bool,
    closed: bool,
    error: Option<String>,
}

impl Form {
    fn new(
        core: AppContext,
        owner: WeakEntity<Workbench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(locale::commit_message("workspace", "namePlaceholder"))
        });
        cx.subscribe_in(
            &input,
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
        Self {
            owner,
            core,
            input,
            busy: false,
            closed: false,
            error: None,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .input
            .read(cx)
            .value()
            .trim_matches(locale::web_whitespace)
            .to_owned();
        if self.closed || self.busy || name.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let core = self.core.clone();
        let operation = cx
            .background_executor()
            .spawn(async move { create_workspace(&core, name) });
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |form, cx| match operation.await {
            Ok(workspace) => {
                _ = cx.update(|window, cx| {
                    _ = owner.update(cx, |owner, cx| owner.workspace_created(workspace, cx));
                    _ = form.update(cx, |form, cx| form.close(window, cx));
                });
            }
            Err(error) => {
                _ = form.update_in(cx, |form, _, cx| {
                    form.busy = false;
                    form.error = Some(locale::app_error(&error));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy {
            self.close(window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            window.close_dialog(cx);
        }
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.input.read(cx).value();
        let enabled = !self.busy && !name.trim_matches(locale::web_whitespace).is_empty();
        div()
            .id("create-workspace")
            .flex()
            .flex_col()
            .gap_3()
            .child(
                Input::new(&self.input)
                    .disabled(self.busy)
                    .aria_label(locale::commit_message("workspace", "namePlaceholder")),
            )
            .when_some(self.error.as_ref(), |form, error| {
                form.child(
                    div()
                        .id("create-workspace-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        ui::button(
                            locale::commit_message("action", "cancel"),
                            !self.busy,
                            cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::primary(ui::button(
                            locale::commit_message("action", "create"),
                            enabled,
                            cx.listener(|form, _, window, cx| form.submit(window, cx)),
                        ))
                        .flex_1(),
                    ),
            )
    }
}
