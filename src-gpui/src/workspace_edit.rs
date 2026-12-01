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
        input::{Copy, Cut, Input, InputEvent, InputState, Paste, Redo, SelectAll, Undo},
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
        OpenWorkspaceAi,
        ExportWorkspace,
        ImportWorkspace,
        DeleteWorkspace,
        UnavailableWorkspaceAction
    ]
);

pub(crate) fn menu_title() -> &'static str {
    locale::menu("menus.workspace")
}

static MENU_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The macOS menu bar is rebuilt when this changes. A language switch does
/// not change workspace or repository state, so the render key includes it.
pub(crate) fn menu_epoch() -> u64 {
    MENU_EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn refresh_native_menus() {
    MENU_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn create_label() -> &'static str {
    locale::menu("workspace.new.label")
}

pub(crate) fn native_menu(
    has_workspace: bool,
    has_repo: bool,
    branch: crate::pr_dialog::MenuAvailability,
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
    ensure_app_item(
        app_menu,
        |action| action.is::<crate::settings::Open>(),
        locale::menu("app.settings"),
        MenuItem::action(locale::menu("app.settings"), crate::settings::Open),
        0,
    );
    ensure_app_item(
        app_menu,
        |action| action.is::<crate::about::Open>(),
        locale::menu("app.aboutGitWave"),
        MenuItem::action(locale::menu("app.aboutGitWave"), crate::about::Open),
        0,
    );
    ensure_app_item(
        app_menu,
        |action| action.is::<crate::update_check::Check>(),
        locale::menu("app.checkUpdates"),
        MenuItem::action(locale::menu("app.checkUpdates"), crate::update_check::Check),
        1,
    );
    install_workbench_menus(
        &mut menus,
        editable.then(|| {
            [
                native_workspace_menu(has_workspace),
                crate::repository_add::native_menu(
                    has_workspace,
                    has_repo,
                    has_repo && !crate::status::is_sync_busy(cx),
                ),
                crate::pr_dialog::native_menu(branch),
            ]
        }),
    );
    cx.set_menus(menus);
}

fn native_workspace_menu(has_workspace: bool) -> Menu {
    Menu::new(menu_title()).items([
        MenuItem::action(create_label(), NewWorkspace),
        selected_workspace_item("workspace.rename.label", RenameWorkspace, has_workspace),
        selected_workspace_item("workspace.ai.label", OpenWorkspaceAi, has_workspace),
        selected_workspace_item("workspace.export.label", ExportWorkspace, has_workspace),
        MenuItem::action(locale::menu("workspace.import.label"), ImportWorkspace),
        selected_workspace_item("workspace.delete.label", DeleteWorkspace, has_workspace),
    ])
}

fn ensure_app_item(
    menu: &mut Menu,
    is_action: impl Fn(&dyn std::any::Any) -> bool,
    title: &'static str,
    item: MenuItem,
    insert_at: usize,
) {
    if let Some(existing) = menu.items.iter_mut().find(
        |entry| matches!(entry, MenuItem::Action { action, .. } if is_action(action.as_any())),
    ) && let MenuItem::Action { name, .. } = existing
    {
        *name = title.into();
        return;
    }
    let at = insert_at.min(menu.items.len());
    menu.items.insert(at, item);
}

/// Rebuild translated menu slots after the application menu. Editing the
/// focused input is also available when the Workspace catalog is read-only.
fn install_workbench_menus(menus: &mut Vec<Menu>, workbench: Option<[Menu; 3]>) {
    menus.truncate(1);
    menus.push(native_edit_menu());
    menus.extend(workbench.into_iter().flatten());
}

fn native_edit_menu() -> Menu {
    Menu::new(locale::menu("menus.edit")).items([
        MenuItem::os_action("Undo", Undo, OsAction::Undo),
        MenuItem::os_action("Redo", Redo, OsAction::Redo),
        MenuItem::Separator,
        MenuItem::os_action("Cut", Cut, OsAction::Cut),
        MenuItem::os_action("Copy", Copy, OsAction::Copy),
        MenuItem::os_action("Paste", Paste, OsAction::Paste),
        MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
    ])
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
                    PopupMenuItem::new(locale::menu("workspace.ai.label"))
                        .action(Box::new(OpenWorkspaceAi))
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

#[cfg(test)]
mod tests {
    use super::{
        Copy, Cut, OpenWorkspaceAi, Paste, Redo, SelectAll, Undo, install_workbench_menus,
        native_workspace_menu,
    };
    use gpui_kit::{Menu, MenuItem, OsAction};

    #[test]
    fn workspace_ai_native_menu_requires_a_selected_workspace() {
        for has_workspace in [false, true] {
            let menu = native_workspace_menu(has_workspace);
            let MenuItem::Action {
                name,
                disabled,
                action,
                ..
            } = &menu.items[2]
            else {
                panic!("expected an AI settings action");
            };
            assert_eq!(name.as_ref(), crate::locale::menu("workspace.ai.label"));
            assert_eq!(*disabled, !has_workspace);
            assert_eq!(action.as_any().is::<OpenWorkspaceAi>(), has_workspace);
        }
    }

    #[test]
    fn a_translated_title_replaces_the_menu_in_its_slot() {
        let mut menus = vec![
            Menu::new("GitWave"),
            Menu::new("Workspace"),
            Menu::new("Repository"),
            Menu::new("Branch"),
            Menu::new("Workspace"),
        ];
        install_workbench_menus(
            &mut menus,
            Some([Menu::new("工作区"), Menu::new("仓库"), Menu::new("分支")]),
        );
        assert_eq!(menus.len(), 5);
        assert_eq!(menus[0].name.as_ref(), "GitWave");
        assert_eq!(menus[1].name.as_ref(), crate::locale::menu("menus.edit"));
        assert_eq!(menus[2].name.as_ref(), "工作区");
        assert_eq!(menus[3].name.as_ref(), "仓库");
        assert_eq!(menus[4].name.as_ref(), "分支");
    }

    #[test]
    fn read_only_menu_still_routes_editing_to_the_focused_input() {
        use std::any::TypeId;

        let mut menus = vec![Menu::new("GitWave"), Menu::new("Workspace")];
        install_workbench_menus(&mut menus, None);
        assert_eq!(menus.len(), 2);
        let items = &menus[1].items;
        assert_eq!(items.len(), 7);
        assert!(matches!(items[2], MenuItem::Separator));
        for (index, selector, input_action) in [
            (0, OsAction::Undo, TypeId::of::<Undo>()),
            (1, OsAction::Redo, TypeId::of::<Redo>()),
            (3, OsAction::Cut, TypeId::of::<Cut>()),
            (4, OsAction::Copy, TypeId::of::<Copy>()),
            (5, OsAction::Paste, TypeId::of::<Paste>()),
            (6, OsAction::SelectAll, TypeId::of::<SelectAll>()),
        ] {
            let MenuItem::Action {
                action, os_action, ..
            } = &items[index]
            else {
                panic!("expected an Edit menu action");
            };
            assert!(*os_action == Some(selector));
            assert_eq!(action.as_any().type_id(), input_action);
        }
    }
}
