//! Initialize or add local Git working trees in the selected private Workspace.
use crate::{
    Workbench, history::icon, hooks_dialog::OpenHooks, lfs_dialog::OpenLfs, locale, palette,
    repository_clone::CloneRepository, status, ui, workspace_edit, worktree_dialog::CreateWorktree,
};
use gitwave_core::{
    application::{
        AppContext,
        use_cases::{add_local_repos, init_repo},
    },
    domain::workspace::AddReposSummary,
};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Selectable, Sizable, WindowExt,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        input::{Input, InputEvent, InputState},
        menu::{PopupMenu, PopupMenuItem},
        popover::Popover,
    },
    prelude::*,
    *,
};
use std::cell::Cell;

actions!(
    repository_add,
    [AddLocalRepositories, InitializeRepository, FetchRepository]
);

pub(crate) fn fetch_from_menu(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if !fetch_menu_enabled(owner.read(cx).active.is_some(), status::is_sync_busy(cx)) {
        return;
    }
    let Some(repo) = owner.read(cx).active_repo().cloned() else {
        return;
    };
    repo.update(cx, |view, cx| view.fetch(window, cx));
}

pub(crate) fn fetch_menu_enabled(has_repo: bool, sync_busy: bool) -> bool {
    has_repo && !sync_busy
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Add,
    Init,
}

impl Mode {
    fn title(self) -> &'static str {
        text(match self {
            Self::Add => "addLocalTitle",
            Self::Init => "initTitle",
        })
    }
}

fn text(key: &str) -> &'static str {
    locale::commit_message("repo", key)
}

fn menu_title() -> &'static str {
    locale::menu("menus.repository")
}

pub(crate) fn native_menu(has_workspace: bool, has_repo: bool, can_fetch: bool) -> Menu {
    Menu::new(menu_title()).items([
        workspace_edit::selected_workspace_item(
            "repository.init.label",
            InitializeRepository,
            has_workspace,
        ),
        workspace_edit::selected_workspace_item(
            "repository.clone.label",
            CloneRepository,
            has_workspace,
        ),
        workspace_edit::selected_workspace_item(
            "repository.add.label",
            AddLocalRepositories,
            has_workspace,
        ),
        workspace_edit::selected_workspace_item(
            "repository.fetch.label",
            FetchRepository,
            can_fetch,
        ),
        workspace_edit::selected_workspace_item("repository.lfs.label", OpenLfs, has_repo),
        workspace_edit::selected_workspace_item("repository.hooks.label", OpenHooks, has_repo),
        workspace_edit::selected_workspace_item(
            "repository.worktreeNew.label",
            CreateWorktree,
            has_repo,
        ),
    ])
}

pub(crate) fn menu(
    focus: &FocusHandle,
    has_workspace: bool,
    has_repo: bool,
    can_fetch: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let menu_state = window.use_keyed_state("repository-menu-content", cx, |_, _| None);
    let close_menu = menu_state.clone();
    let focus = focus.clone();
    let elevated = rgb(palette::elevated());
    Popover::new("repository-application-menu")
        .appearance(false)
        .overlay_closable(false)
        .offset(px(6.))
        // The outside outline adds 1px to the surface's 7px corner radius.
        .rounded(px(7.))
        .bg(elevated)
        // The compiled Tauri .shadow-modal class uses the same ink in both themes.
        // Clip the Kit shadow and keep the outline outside the surface bounds.
        .overflow_hidden()
        .shadow(vec![
            BoxShadow::new(px(0.), px(12.), hsla(0., 0., 0., 0.18)).blur_radius(px(16.)),
            BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.08)).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(0.), rgb(palette::border_default()).into())
                .spread_radius(px(1.)),
        ])
        .trigger(RepositoryMenuTrigger {
            focus: focus.clone(),
            open: false,
        })
        .on_open_change(move |open, _, cx| {
            if !open {
                close_menu.update(cx, |menu, _| *menu = None);
            }
        })
        .content(move |_, window, cx| {
            if let Some(menu) = menu_state.read(cx).clone() {
                return repository_menu_surface(menu);
            }
            let menu = PopupMenu::build(window, cx, |menu, _, _| {
                // PopupMenu applies this to its items container inside the 1px border.
                menu.min_w(px(178.))
                    .accessibility_label(menu_title())
                    .action_context(focus.clone())
                    .item(repository_menu_item(
                        "repository.init.label",
                        IconName::FolderGit2,
                        InitializeRepository,
                        has_workspace,
                    ))
                    .item(repository_menu_item(
                        "repository.clone.label",
                        IconName::Download,
                        CloneRepository,
                        has_workspace,
                    ))
                    .item(repository_menu_item(
                        "repository.add.label",
                        IconName::FolderOpen,
                        AddLocalRepositories,
                        has_workspace,
                    ))
                    .item(repository_menu_item(
                        "repository.fetch.label",
                        IconName::ArrowDownUp,
                        FetchRepository,
                        can_fetch,
                    ))
                    .item(repository_menu_item(
                        "repository.lfs.label",
                        IconName::Package,
                        OpenLfs,
                        has_repo,
                    ))
                    .item(repository_menu_item(
                        "repository.hooks.label",
                        IconName::Webhook,
                        OpenHooks,
                        has_repo,
                    ))
                    .item(repository_menu_item(
                        "repository.worktreeNew.label",
                        IconName::FolderTree,
                        CreateWorktree,
                        has_repo,
                    ))
            });
            menu_state.update(cx, |slot, _| *slot = Some(menu.clone()));
            menu.focus_handle(cx).focus(window, cx);

            let popover = cx.weak_entity();
            window
                .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                    _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                })
                .detach();
            repository_menu_surface(menu)
        })
}

#[derive(IntoElement)]
struct RepositoryMenuTrigger {
    focus: FocusHandle,
    open: bool,
}

impl Selectable for RepositoryMenuTrigger {
    fn selected(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for RepositoryMenuTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let elevated = rgb(palette::elevated()).into();
        let primary = rgb(palette::text_primary()).into();
        let foreground = if self.open {
            primary
        } else {
            cx.theme().secondary_foreground
        };
        Button::new("repository-menu-trigger")
            .small()
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(foreground)
                    .hover_foreground(primary)
                    .hover(elevated)
                    .active(elevated),
            )
            .open(self.open)
            .h(px(28.))
            .track_focus(&self.focus)
            .label(menu_title())
    }
}

fn repository_menu_surface(menu: Entity<PopupMenu>) -> Div {
    let padding_height = px(6.);
    let padding = || {
        div()
            .absolute()
            .left_0()
            .right_0()
            .h(padding_height)
            .capture_any_mouse_down(|_, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
            })
    };
    // Register the strips before PopupMenu's outside-press handler.
    div()
        .relative()
        .py(padding_height)
        .child(padding().top_0())
        .child(padding().bottom_0())
        .child(div().overflow_hidden().child(menu))
}

fn repository_menu_item(
    key: &'static str,
    icon: IconName,
    action: impl Action,
    enabled: bool,
) -> PopupMenuItem {
    let label = locale::menu(key);
    // GPUI Kit adds a 2px gap between rows.
    PopupMenuItem::element(move |_, _| {
        div()
            .h(px(36.))
            .min_w_0()
            .flex()
            .items_center()
            .child(div().truncate().child(label))
    })
    .accessibility_label(label)
    .icon(Icon::new(icon).with_size(px(14.)))
    .action(Box::new(action))
    .disabled(!enabled)
}

pub(crate) fn open(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    open_form(Mode::Add, owner, window, cx);
}

pub(crate) fn open_init(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    open_form(Mode::Init, owner, window, cx);
}

fn open_form(mode: Mode, owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    let Some(workspace) = view.workspace.filter(|_| view.catalog.editable) else {
        return;
    };
    let id = view.catalog.workspaces[workspace].id.clone();
    let core = view.catalog.context.clone();
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));

    let form = cx.new(|cx| Form::new(mode, owner.downgrade(), core, id, window, cx));
    let focus = form.read(cx).input.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let busy = form.read(cx).submitting;
        let cancel = form.clone();
        let dismissed = form.clone();
        let close = form.clone();
        ui::dialog_surface(
            cx,
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).submitting)
                .on_close(move |_, _, cx| dismissed.update(cx, |form, _| form.closed = true)),
            window,
            mode.title(),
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
                        .id("add-repositories-title")
                        .role(Role::Heading)
                        .child(mode.title()),
                )
                .child(
                    gpui_kit::base::Button::new("close-add-repositories")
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

struct Form {
    mode: Mode,
    owner: WeakEntity<Workbench>,
    core: AppContext,
    workspace: String,
    input: Entity<InputState>,
    paths: Vec<String>,
    picked_path: Option<PickedPath>,
    browsing: bool,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

pub(crate) struct PickedPath {
    pub(crate) path: String,
    pub(crate) display: String,
}

impl PickedPath {
    pub(crate) fn new(path: &str) -> Self {
        // A single-line Kit input strips these characters from its value.
        let display = path
            .replace('\t', "\\t")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        Self {
            path: path.to_owned(),
            display,
        }
    }
}

fn new_path(paths: &[String], path: &str) -> bool {
    !path.is_empty() && !paths.iter().any(|existing| existing == path)
}

fn append_path(paths: &mut Vec<String>, path: &str) {
    if new_path(paths, path) {
        paths.push(path.to_owned());
    }
}

impl Form {
    fn new(
        mode: Mode,
        owner: WeakEntity<Workbench>,
        core: AppContext,
        workspace: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = match mode {
            Mode::Add => "/Users/me/projects/existing",
            Mode::Init => "/Users/me/projects/new",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe_in(
            &input,
            window,
            |form, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. }
                    if !form.closed && !form.submitting && !form.browsing =>
                {
                    if form.mode == Mode::Init {
                        form.submit(window, cx);
                        return;
                    }
                    let input_value = input.read(cx).value();
                    append_path(
                        &mut form.paths,
                        input_value.trim_matches(locale::web_whitespace),
                    );
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    cx.notify();
                }
                InputEvent::Change => {
                    form.picked_path
                        .take_if(|picked| picked.display != input.read(cx).value().as_str());
                    form.error = None;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        Self {
            mode,
            owner,
            core,
            workspace,
            input,
            paths: Vec::new(),
            picked_path: None,
            browsing: false,
            submitting: false,
            closed: false,
            error: None,
        }
    }

    fn path_input<'a>(&'a self, value: &'a str) -> &'a str {
        self.picked_path
            .as_ref()
            .filter(|picked| picked.display == value)
            .map_or_else(
                || value.trim_matches(locale::web_whitespace),
                |picked| picked.path.as_str(),
            )
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.browsing || self.submitting {
            return;
        }
        self.browsing = true;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: self.mode == Mode::Add,
            prompt: Some(
                locale::menu(match self.mode {
                    Mode::Add => "repository.add.text",
                    Mode::Init => "repository.init.text",
                })
                .into(),
            ),
        });
        cx.spawn_in(window, async move |form, cx| {
            let selected = picker
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            _ = form.update_in(cx, |form, window, cx| {
                form.browsing = false;
                if form.closed {
                    return;
                }
                match selected {
                    Ok(Some(paths)) => {
                        form.error = None;
                        for path in paths {
                            if let Some(path) = path.to_str() {
                                if form.mode == Mode::Add {
                                    append_path(&mut form.paths, path);
                                } else {
                                    let picked = PickedPath::new(path);
                                    form.input.update(cx, |input, cx| {
                                        input.set_value(picked.display.clone(), window, cx)
                                    });
                                    form.picked_path = Some(picked);
                                    break;
                                }
                            } else {
                                form.error = Some(
                                    locale::label(
                                        "Some folder paths could not be read",
                                        "部分目录路径无法读取",
                                    )
                                    .into(),
                                );
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => form.error = Some(error),
                }
                form.input.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.submitting || self.browsing {
            return;
        }
        let mut paths = self.paths.clone();
        let input = self.input.read(cx).value();
        append_path(&mut paths, self.path_input(&input));
        if paths.is_empty() {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();
        let core = self.core.clone();
        let workspace = self.workspace.clone();
        let target = workspace.clone();
        let owner = self.owner.clone();
        let mode = self.mode;
        let operation = cx.background_executor().spawn(async move {
            match mode {
                Mode::Add => add_local_repos(&core, &target, paths),
                Mode::Init => {
                    let path = paths.pop().expect("validated repository destination");
                    init_repo(&core, target, path).map(|repo| AddReposSummary {
                        added: vec![repo],
                        ..Default::default()
                    })
                }
            }
        });
        cx.spawn_in(window, async move |form, cx| {
            let result = operation.await;
            _ = cx.update(|window, cx| match result {
                Ok(summary) if !summary.added.is_empty() => {
                    inform_partial(&summary, cx);
                    _ = owner.update(cx, |owner, cx| {
                        owner.repositories_added(&workspace, summary.added, true, cx)
                    });
                    _ = form.update(cx, |form, cx| form.close(window, cx));
                }
                other => {
                    let message = match other {
                        Ok(summary) => {
                            if let Some(first) = summary.failed.first() {
                                text("addAllFailed")
                                    .replace("{{error}}", &locale::app_error(&first.error))
                            } else {
                                text("addAllSkipped")
                                    .replace("{{count}}", &summary.skipped.len().to_string())
                            }
                        }
                        Err(error) => locale::app_error(&error),
                    };
                    _ = form.update(cx, |form, cx| {
                        form.submitting = false;
                        form.error = Some(message);
                        form.input.read(cx).focus_handle(cx).focus(window, cx);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.submitting {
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

fn inform_partial(summary: &AddReposSummary, cx: &mut App) {
    if !summary.skipped.is_empty() || !summary.failed.is_empty() {
        let message = locale::status_message("repoAddedPartial")
            .replace("{{added}}", &summary.added.len().to_string())
            .replace("{{skipped}}", &summary.skipped.len().to_string())
            .replace("{{failed}}", &summary.failed.len().to_string());
        status::inform(message, cx);
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input.read(cx).value();
        let count = self.paths.len() + usize::from(new_path(&self.paths, self.path_input(&input)));
        let selected = text("addLocalSelected").replace("{{count}}", &self.paths.len().to_string());
        let confirm = match self.mode {
            Mode::Add => locale::commit_message("action", "addRepositories")
                .replace("{{count}}", &count.to_string()),
            Mode::Init => locale::commit_message("action", "create").into(),
        };
        let browse = locale::label("Browse for directory", "浏览目录");
        let list = div()
            .id("add-local-paths")
            .max_h(px(160.))
            .overflow_y_scroll()
            .children(self.paths.iter().enumerate().map(|(index, path)| {
                let path_for_removal = path.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .px_2()
                    .bg(rgb(crate::palette::secondary()))
                    .child(div().min_w_0().flex_1().truncate().child(path.clone()))
                    .child(
                        gpui_kit::base::Button::new(("remove-add-repo-path", index))
                            .disabled(self.submitting)
                            .accessibility_label(locale::common("remove"))
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("x", 12.))
                            .on_click(cx.listener(move |form, _, _, cx| {
                                if !form.submitting {
                                    form.paths.retain(|path| path != &path_for_removal);
                                    form.error = None;
                                    cx.notify();
                                }
                            })),
                    )
            }));
        div()
            .id("add-local-repositories")
            .flex()
            .flex_col()
            .gap_3()
            .child(text(match self.mode {
                Mode::Add => "addLocalDescription",
                Mode::Init => "initDescription",
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(text("location"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div().min_w_0().flex_1().child(
                                    Input::new(&self.input)
                                        .disabled(self.submitting)
                                        .aria_label(text("location")),
                                ),
                            )
                            .child(
                                gpui_kit::base::Button::new("browse-add-repos")
                                    .disabled(self.submitting || self.browsing)
                                    .accessibility_label(browse)
                                    .size(px(30.))
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("folder-open", 14.))
                                    .on_click(
                                        cx.listener(|form, _, window, cx| form.browse(window, cx)),
                                    ),
                            ),
                    )
                    .when(self.mode == Mode::Add && self.paths.is_empty(), |body| {
                        body.child(text("addLocalEmptyHint"))
                    })
                    .when(!self.paths.is_empty(), |body| {
                        body.child(selected).child(list)
                    }),
            )
            .when_some(self.error.as_ref(), |body, error| {
                body.child(
                    div()
                        .id("add-local-repos-error")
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
                            !self.submitting,
                            cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                confirm,
                                count != 0 && !self.submitting && !self.browsing,
                                cx.listener(|form, _, window, cx| form.submit(window, cx)),
                            ),
                        )
                        .flex_1(),
                    ),
            )
    }
}

#[cfg(test)]
#[path = "repository_add_fetch_tests.rs"]
mod fetch_tests;
