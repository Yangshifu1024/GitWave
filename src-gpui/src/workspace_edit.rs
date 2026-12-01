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
    assets::IconName,
    component::{
        Icon, Sizable, WindowExt,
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

actions!(
    native_menu,
    [
        HideApplication,
        HideOtherApplications,
        ShowAllApplications,
        MinimizeWindow,
        ZoomWindow,
        ToggleFullScreen,
        BringAllToFront
    ]
);

pub(crate) fn init_native_menu_actions(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApplication, None),
        KeyBinding::new("cmd-alt-h", HideOtherApplications, None),
        KeyBinding::new("cmd-q", crate::quit_confirm::Request, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
    ]);
    cx.on_action(|_: &HideApplication, cx| cx.hide());
    cx.on_action(|_: &HideOtherApplications, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAllApplications, cx| cx.unhide_other_apps());
    cx.on_action(|_: &BringAllToFront, cx| {
        cx.defer(|cx| {
            cx.activate(true);
            for handle in cx.windows() {
                _ = handle.update(cx, |_, window, _| window.activate_window());
            }
        });
    });
    on_active_window::<MinimizeWindow>(Window::minimize_window, cx);
    on_active_window::<ZoomWindow>(Window::zoom_window, cx);
    on_active_window::<ToggleFullScreen>(Window::toggle_fullscreen, cx);
}

fn on_active_window<A: Action>(run: fn(&Window), cx: &mut App) {
    cx.on_action(move |_: &A, cx| {
        if let Some(handle) = cx.active_window() {
            cx.defer(move |cx| {
                _ = handle.update(cx, |_, window, _| run(window));
            });
        }
    });
}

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
    let workbench = editable.then(|| {
        [
            native_workspace_menu(has_workspace),
            crate::repository_add::native_menu(
                has_workspace,
                has_repo,
                has_repo && !crate::status::is_sync_busy(cx),
            ),
            crate::pr_dialog::native_menu(branch),
        ]
    });
    cx.set_menus(native_menus(workbench));
}

fn native_menus(workbench: Option<[Menu; 3]>) -> Vec<Menu> {
    let mut menus = vec![native_application_menu(), native_edit_menu()];
    menus.extend(workbench.into_iter().flatten());
    menus.push(native_window_menu());
    menus
}

fn native_application_menu() -> Menu {
    Menu::new("GitWave").items([
        MenuItem::action(locale::menu("app.aboutGitWave"), crate::about::Open),
        MenuItem::action(locale::menu("app.checkUpdates"), crate::update_check::Check),
        MenuItem::Separator,
        MenuItem::action(locale::menu("app.settings"), crate::settings::Open),
        MenuItem::Separator,
        MenuItem::action(
            locale::label("Hide GitWave", "隐藏 GitWave"),
            HideApplication,
        ),
        MenuItem::action(
            locale::label("Hide Others", "隐藏其他应用"),
            HideOtherApplications,
        ),
        MenuItem::action(locale::label("Show All", "显示全部"), ShowAllApplications),
        MenuItem::Separator,
        MenuItem::action(
            locale::label("Quit GitWave", "退出 GitWave"),
            crate::quit_confirm::Request,
        ),
    ])
}

fn native_window_menu() -> Menu {
    Menu::new(locale::menu("menus.window")).items([
        MenuItem::action("Minimize", MinimizeWindow),
        MenuItem::action("Zoom", ZoomWindow),
        MenuItem::action("Enter Full Screen", ToggleFullScreen),
        MenuItem::Separator,
        MenuItem::action("Bring All to Front", BringAllToFront),
    ])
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
                        .icon(Icon::new(IconName::Settings).with_size(px(14.)))
                        .action(Box::new(crate::settings::Open)),
                )
                .item(
                    PopupMenuItem::new(locale::menu("file.about.label"))
                        .icon(Icon::new(IconName::Info).with_size(px(14.)))
                        .action(Box::new(crate::about::Open)),
                )
                .item(
                    PopupMenuItem::new(locale::menu("file.checkUpdates.label"))
                        .icon(Icon::new(IconName::RefreshCw).with_size(px(14.)))
                        .action(Box::new(crate::update_check::Check)),
                )
                .separator()
                .item(
                    PopupMenuItem::new(locale::menu("file.quit.label"))
                        .icon(Icon::new(IconName::Power).with_size(px(14.)))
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
                .item(
                    PopupMenuItem::new(create_label())
                        .icon(Icon::new(IconName::FolderPlus).with_size(px(14.)))
                        .action(Box::new(NewWorkspace)),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.rename.label"))
                        .icon(Icon::new(IconName::Pencil).with_size(px(14.)))
                        .action(Box::new(RenameWorkspace))
                        .disabled(!has_workspace),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.ai.label"))
                        .icon(Icon::new(IconName::Sparkles).with_size(px(14.)))
                        .action(Box::new(OpenWorkspaceAi))
                        .disabled(!has_workspace),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.export.label"))
                        .icon(Icon::new(IconName::ArrowUpFromLine).with_size(px(14.)))
                        .action(Box::new(ExportWorkspace))
                        .disabled(!has_workspace),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.import.label"))
                        .icon(Icon::new(IconName::ArrowDownToLine).with_size(px(14.)))
                        .action(Box::new(ImportWorkspace)),
                )
                .item(
                    PopupMenuItem::new(locale::menu("workspace.delete.label"))
                        .icon(Icon::new(IconName::Trash).with_size(px(14.)))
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
        BringAllToFront, Copy, Cut, HideApplication, HideOtherApplications, MinimizeWindow,
        OpenWorkspaceAi, Paste, Redo, SelectAll, ShowAllApplications, ToggleFullScreen, Undo,
        ZoomWindow, native_menus, native_workspace_menu,
    };
    use gpui_kit::{Menu, MenuItem, OsAction};
    use std::any::TypeId;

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
    fn translated_workbench_menus_stay_between_edit_and_window() {
        let menus = native_menus(Some([
            Menu::new("工作区"),
            Menu::new("仓库"),
            Menu::new("分支"),
        ]));
        let titles: Vec<_> = menus.iter().map(|menu| menu.name.as_ref()).collect();
        assert_eq!(
            titles,
            [
                "GitWave",
                crate::locale::menu("menus.edit"),
                "工作区",
                "仓库",
                "分支",
                crate::locale::menu("menus.window"),
            ]
        );
    }

    #[test]
    fn read_only_menu_still_routes_editing_to_the_focused_input() {
        let menus = native_menus(None);
        assert_eq!(menus.len(), 3);
        assert_eq!(menus[2].name.as_ref(), crate::locale::menu("menus.window"));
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

    #[test]
    fn application_and_window_menus_keep_system_actions_and_guarded_quit() {
        let menus = native_menus(None);
        let action_types = |menu: &Menu| -> Vec<_> {
            menu.items
                .iter()
                .map(|item| match item {
                    MenuItem::Action {
                        action, disabled, ..
                    } => {
                        assert!(!disabled);
                        Some(action.as_any().type_id())
                    }
                    MenuItem::Separator => None,
                    _ => panic!("expected a system action or a separator"),
                })
                .collect()
        };
        assert_eq!(
            action_types(&menus[0]),
            [
                Some(TypeId::of::<crate::about::Open>()),
                Some(TypeId::of::<crate::update_check::Check>()),
                None,
                Some(TypeId::of::<crate::settings::Open>()),
                None,
                Some(TypeId::of::<HideApplication>()),
                Some(TypeId::of::<HideOtherApplications>()),
                Some(TypeId::of::<ShowAllApplications>()),
                None,
                Some(TypeId::of::<crate::quit_confirm::Request>()),
            ]
        );
        assert_eq!(
            action_types(&menus[2]),
            [
                Some(TypeId::of::<MinimizeWindow>()),
                Some(TypeId::of::<ZoomWindow>()),
                Some(TypeId::of::<ToggleFullScreen>()),
                None,
                Some(TypeId::of::<BringAllToFront>()),
            ]
        );
    }
}
