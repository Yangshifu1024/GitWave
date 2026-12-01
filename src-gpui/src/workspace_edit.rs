//! Workspace name editing and its application menu actions.
use crate::{Workbench, locale, ui};
use gitwave_core::{
    application::{AppContext, create_workspace, rename_workspace},
    domain::{
        error::Result,
        workspace::{RenamedWorkspace, Workspace},
    },
};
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

actions!(
    workspace_edit,
    [
        NewWorkspace,
        RenameWorkspace,
        ExportWorkspace,
        ImportWorkspace,
        DeleteWorkspace,
        UnavailableWorkspaceAction
    ]
);

pub(crate) fn menu_title() -> &'static str {
    locale::menu("menus.workspace")
}

fn create_label() -> &'static str {
    locale::menu("workspace.new.label")
}

pub(crate) fn native_menu(
    has_workspace: bool,
    has_repo: bool,
    can_new: bool,
    can_sync: bool,
    editable: bool,
    cx: &App,
) {
    let mut menus: Vec<_> = cx
        .get_menus()
        .unwrap_or_default()
        .into_iter()
        .map(platform_menu)
        .collect();
    if menus.is_empty() {
        menus.push(Menu::new("GitWave"));
    }
    let app_menu = &mut menus[0];
    if !app_menu.items.iter().any(|item| {
        matches!(item, MenuItem::Action { action, .. } if action.as_any().is::<crate::settings::Open>())
    }) {
        app_menu.items.insert(
            0,
            MenuItem::action(locale::menu("app.settings"), crate::settings::Open),
        );
    }
    if !app_menu.items.iter().any(|item| {
        matches!(item, MenuItem::Action { action, .. } if action.as_any().is::<crate::about::Open>())
    }) {
        app_menu.items.insert(
            0,
            MenuItem::action(locale::menu("app.aboutGitWave"), crate::about::Open),
        );
    }
    if !app_menu.items.iter().any(|item| {
        matches!(item, MenuItem::Action { action, .. } if action.as_any().is::<crate::update_check::Check>())
    }) {
        app_menu.items.insert(
            1,
            MenuItem::action(locale::menu("app.checkUpdates"), crate::update_check::Check),
        );
    }
    if !editable {
        cx.set_menus(menus);
        return;
    }
    let workspace = Menu::new(menu_title()).items([
        MenuItem::action(create_label(), NewWorkspace),
        selected_workspace_item("workspace.rename.label", RenameWorkspace, has_workspace),
        selected_workspace_item("workspace.export.label", ExportWorkspace, has_workspace),
        MenuItem::action(locale::menu("workspace.import.label"), ImportWorkspace),
        selected_workspace_item("workspace.delete.label", DeleteWorkspace, has_workspace),
    ]);
    for menu in [
        workspace,
        crate::repository_add::native_menu(
            has_workspace,
            has_repo,
            has_repo && !crate::status::is_sync_busy(cx),
        ),
        crate::pr_dialog::native_menu(can_new, can_sync, has_repo),
    ] {
        if let Some(existing) = menus
            .iter_mut()
            .skip(1)
            .find(|entry| entry.name == menu.name)
        {
            *existing = menu;
        } else {
            menus.push(menu);
        }
    }
    cx.set_menus(menus);
}

pub(crate) fn selected_workspace_item(key: &str, action: impl Action, enabled: bool) -> MenuItem {
    let label = locale::menu(key);
    if enabled {
        MenuItem::action(label, action)
    } else {
        // AppKit validates the action whenever it opens the menu.
        MenuItem::action(label, UnavailableWorkspaceAction).disabled(true)
    }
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

pub(crate) fn file_menu(focus: &FocusHandle) -> impl IntoElement + use<> {
    let focus = focus.clone();
    Button::new("file-application-menu")
        .small()
        .ghost()
        .track_focus(&focus)
        .label(locale::menu("menus.file"))
        .dropdown_menu(move |menu, _, _| {
            menu.action_context(focus.clone())
                .item(
                    PopupMenuItem::new(locale::menu("file.settings.label"))
                        .action(Box::new(crate::settings::Open)),
                )
                .item(
                    PopupMenuItem::new(locale::menu("file.about.label"))
                        .action(Box::new(crate::about::Open)),
                )
                .item(
                    PopupMenuItem::new(locale::menu("file.checkUpdates.label"))
                        .icon(gpui_kit::assets::IconName::RefreshCw)
                        .action(Box::new(crate::update_check::Check)),
                )
                .separator()
                .item(
                    PopupMenuItem::new(locale::menu("file.quit.label"))
                        .icon(gpui_kit::assets::IconName::Power)
                        .action(Box::new(crate::quit_confirm::Request)),
                )
        })
}

pub(crate) fn menu(focus: &FocusHandle, has_workspace: bool) -> impl IntoElement + use<> {
    let focus = focus.clone();
    Button::new("workspace-application-menu")
        .small()
        .ghost()
        .track_focus(&focus)
        .label(menu_title())
        .dropdown_menu(move |menu, _, _| {
            menu.action_context(focus.clone())
                .item(PopupMenuItem::new(create_label()).action(Box::new(NewWorkspace)))
                .item(
                    PopupMenuItem::new(locale::menu("workspace.rename.label"))
                        .action(Box::new(RenameWorkspace))
                        .disabled(!has_workspace),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.export.label"))
                        .action(Box::new(ExportWorkspace))
                        .disabled(!has_workspace),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.import.label"))
                        .action(Box::new(ImportWorkspace)),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.delete.label"))
                        .action(Box::new(DeleteWorkspace))
                        .disabled(!has_workspace),
                )
        })
}

pub(crate) fn open_create(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    open(owner, Edit::Create, window, cx);
}

pub(crate) fn open_rename(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let view = owner.read(cx);
    if let Some(index) = view.workspace {
        let workspace = &view.catalog.workspaces[index];
        let edit = Edit::Rename {
            id: workspace.id.clone(),
            original: workspace.name.clone(),
        };
        open(owner, edit, window, cx);
    }
}

fn open(owner: &Entity<Workbench>, edit: Edit, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) || !owner.read(cx).catalog.editable {
        return;
    }
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));
    let core = owner.read(cx).catalog.context.clone();
    let title = edit.title();
    let form = cx.new(|cx| Form::new(core, owner.downgrade(), edit, window, cx));
    let focus = form.read(cx).input.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let idle = !form.read(cx).busy;
        let cancel = form.clone();
        let closed = form.clone();
        let close = form.clone();
        let title = title.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).busy)
                .on_close(move |_, _, cx| {
                    closed.update(cx, |form, _| form.closed = true);
                }),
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
                        .id("workspace-name-heading")
                        .role(Role::Heading)
                        .child(title),
                )
                .child(
                    gpui_kit::base::Button::new("close-workspace-name")
                        .disabled(!idle)
                        .accessibility_label(locale::label("Close", "关闭"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(crate::palette::secondary()))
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

#[derive(Clone)]
enum Edit {
    Create,
    Rename { id: String, original: String },
}

enum Saved {
    Created(Box<Workspace>),
    Renamed(RenamedWorkspace),
}

impl Edit {
    fn title(&self) -> SharedString {
        match self {
            Self::Create => locale::commit_message("workspace", "createTitle").into(),
            Self::Rename { original, .. } => locale::commit_message("workspace", "renameTitle")
                .replace("{{name}}", original)
                .into(),
        }
    }

    fn save_label(&self) -> &'static str {
        locale::commit_message(
            "action",
            match self {
                Self::Create => "create",
                Self::Rename { .. } => "save",
            },
        )
    }

    fn save(self, core: &AppContext, name: String) -> Result<Saved> {
        match self {
            Self::Create => create_workspace(core, name)
                .map(Box::new)
                .map(Saved::Created),
            Self::Rename { id, .. } => rename_workspace(core, id, name).map(Saved::Renamed),
        }
    }
}

struct Form {
    owner: WeakEntity<Workbench>,
    core: AppContext,
    edit: Edit,
    input: Entity<InputState>,
    busy: bool,
    closed: bool,
    error: Option<String>,
}

impl Form {
    fn new(
        core: AppContext,
        owner: WeakEntity<Workbench>,
        edit: Edit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let input = InputState::new(window, cx);
            match &edit {
                Edit::Create => {
                    input.placeholder(locale::commit_message("workspace", "namePlaceholder"))
                }
                Edit::Rename { original, .. } => input.default_value(original.clone()),
            }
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
            edit,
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
        let edit = self.edit.clone();
        let operation = cx
            .background_executor()
            .spawn(async move { edit.save(&core, name) });
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |form, cx| match operation.await {
            Ok(saved) => {
                _ = cx.update(|window, cx| {
                    _ = owner.update(cx, |owner, cx| match saved {
                        Saved::Created(workspace) => owner.workspace_created(*workspace, cx),
                        Saved::Renamed(workspace) => owner.workspace_renamed(workspace, cx),
                    });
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
            .id("edit-workspace-name")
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
                        .id("edit-workspace-name-error")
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
                            cx,
                            locale::commit_message("action", "cancel"),
                            !self.busy,
                            cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                self.edit.save_label(),
                                enabled,
                                cx.listener(|form, _, window, cx| form.submit(window, cx)),
                            ),
                        )
                        .flex_1(),
                    ),
            )
    }
}
