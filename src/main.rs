#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod ai_settings;
#[cfg(target_os = "linux")]
mod appimage_update;
mod application_menu;
mod auto_refresh;
mod blame;
mod branch_metadata;
mod branch_panel;
mod branch_switch;
mod catalog_remove;
mod command_palette;
mod commit_explain;
mod commit_header;
mod composer;
mod conflicts;
mod context_menu;
mod data;
mod diff;
mod discard;
mod empty;
mod external_tool_picker;
mod fetch_auth;
mod file_context;
mod file_selection;
mod files;
mod fonts;
mod gitignore_editor;
mod graph;
mod history;
mod hooks_dialog;
mod ignore;
mod image_diff;
mod lfs_dialog;
mod locale;
#[cfg(target_os = "macos")]
mod macos_update;
mod merge_dialog;
mod native_runtime;
mod palette;
mod partial_stage;
mod pr_dialog;
mod preferences;
mod pull_dialog;
mod push_dialog;
mod quit_confirm;
mod rebase_dialog;
mod reflog_panel;
mod refs;
mod remotes;
mod repo_list;
mod repository;
mod repository_add;
mod repository_clone;
mod repository_relink;
mod revisions;
mod search;
mod settings;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod signed_update;
mod split;
mod ssh_keys;
mod stash_confirm;
mod stash_detail;
mod stash_dialog;
mod stash_panel;
mod status;
mod submodule_panel;
mod tag_manager;
mod tag_panel;
mod ui;
mod update_check;
#[cfg(target_os = "windows")]
mod windows_update;
mod workspace_edit;
mod workspace_menu;
mod workspace_transfer;
mod worktree_dialog;
mod worktree_panel;

use anyhow::{Context as _, Result};
use data::Catalog;
use external_tool_picker::{Kind as ExternalTool, Picker};
use gitwave_core::domain::workspace::{RenamedWorkspace, RepoRef, RepoStatus, Workspace};
use gitwave_core::infrastructure::history_time;
use gpui_kit::{
    component::{ActiveTheme as _, TitleBar, WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};
use history::Repository;
use repository::RepoView;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

struct Workbench {
    auto_refresh: Entity<auto_refresh::State>,
    updates: Entity<update_check::State>,
    refresh_period: Option<std::time::Duration>,
    refresh_timer: Option<Task<()>>,
    workspace_refresh: HashSet<String>,
    refresh_presence: Option<Task<()>>,
    workbench_focus: FocusHandle,
    refresh_key_down: bool,
    file_action_focus: FocusHandle,
    quit_checking: bool,
    menu: workspace_menu::WorkspaceMenu,
    workspace_action_focus: FocusHandle,
    repository_action_focus: FocusHandle,
    branch_action_focus: FocusHandle,
    sections: empty::Sections,
    repo_list: repo_list::RepoList,
    catalog: Catalog,
    layout: Entity<split::Layout>,
    branch_disclosure: Entity<branch_panel::Disclosure>,
    stash_draft: Entity<stash_dialog::Draft>,
    external_tools: [Entity<Picker>; 2],
    palette: Option<WeakEntity<command_palette::Palette>>,
    workspace: Option<usize>,
    active: Option<usize>,
    native_menu_key: Option<(bool, bool, bool, pr_dialog::MenuAvailability, u64)>,
    opening: Option<Task<()>>,
    // Entities survive tab switches. A result for Atlas can only update Atlas.
    sessions: HashMap<String, Entity<RepoView>>,
}

impl Workbench {
    fn new(
        catalog: Catalog,
        layout: Entity<split::Layout>,
        update_channel: Option<update_check::Channel>,
        cx: &mut Context<Self>,
    ) -> Self {
        let auto_refresh = cx.new(|_| auto_refresh::State::new(catalog.context.clone()));
        cx.observe(&auto_refresh, |view, _, cx| view.schedule_refresh(cx))
            .detach();
        cx.observe(&layout, |_, _, cx| cx.notify()).detach();
        let saved = layout
            .read(cx)
            .prefs
            .last_workspace
            .as_ref()
            .and_then(|id| catalog.workspaces.iter().position(|ws| &ws.id == id));
        let external_tools = [ExternalTool::Terminal, ExternalTool::Editor].map(|kind| {
            let picker = cx.new(|cx| Picker::new(kind, layout.clone(), cx));
            cx.observe(&picker, |_, _, cx| cx.notify()).detach();
            picker
        });
        let mut view = Self {
            auto_refresh,
            updates: cx
                .new(|cx| update_check::State::new(catalog.context.clone(), update_channel, cx)),
            refresh_period: None,
            refresh_timer: None,
            workspace_refresh: HashSet::new(),
            refresh_presence: None,
            workbench_focus: cx.focus_handle(),
            refresh_key_down: false,
            file_action_focus: cx.focus_handle(),
            quit_checking: false,
            sections: Default::default(),
            repo_list: Default::default(),
            menu: workspace_menu::WorkspaceMenu::new(catalog.workspaces.len(), cx),
            workspace_action_focus: cx.focus_handle(),
            repository_action_focus: cx.focus_handle(),
            branch_action_focus: cx.focus_handle(),
            catalog,
            layout,
            branch_disclosure: cx.new(|_| branch_panel::Disclosure::default()),
            stash_draft: cx.new(|_| stash_dialog::Draft::default()),
            external_tools,
            palette: None,
            workspace: None,
            active: None,
            native_menu_key: None,
            opening: None,
            sessions: HashMap::new(),
        };
        view.schedule_refresh(cx);
        if let Some(index) = saved {
            view.select_workspace(index, cx);
        }
        view
    }

    fn select_workspace(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.workspace == Some(index) && (self.opening.is_some() || self.active.is_some()) {
            return;
        }
        self.deactivate(cx);
        self.repo_list.enter();
        let had_workspace = self.workspace.replace(index).is_some();
        if cfg!(target_os = "macos") && self.catalog.editable && !had_workspace {
            workspace_edit::native_menu(
                true,
                false,
                pr_dialog::MenuAvailability::default(),
                true,
                cx,
            );
        }
        let ws = &self.catalog.workspaces[index];
        let target = self
            .layout
            .read(cx)
            .prefs
            .restore_repo(&ws.id, ws.last_active_repo_id.as_deref())
            .map(str::to_owned);
        self.layout.update(cx, |layout, _| {
            layout.prefs.remember(&ws.id, target.as_deref())
        });
        let paths: Vec<_> = ws
            .repos
            .iter()
            .map(|repo| (repo.id.clone(), repo.path.clone()))
            .collect();
        let executor = cx.background_executor().clone();
        // A switch cancels this task and leaves at most one path check in flight.
        self.opening = Some(cx.spawn(async move |this, cx| {
            let mut presence = HashMap::with_capacity(paths.len());
            for (id, path) in paths {
                let status = executor
                    .spawn(async move {
                        let status = data::repo_status(&path);
                        (path, status)
                    })
                    .await;
                presence.insert(id, status);
            }
            _ = this.update(cx, |v, cx| {
                v.opening = None;
                let ws = &mut v.catalog.workspaces[index];
                for repo in &mut ws.repos {
                    if let Some((path, status)) = presence.remove(&repo.id)
                        && path == repo.path
                    {
                        repo.status = status;
                    }
                }
                if let Some(repo) = data::restored_repo(&ws.repos, target.as_deref()) {
                    v.select_repo(repo, cx);
                } else {
                    v.layout
                        .update(cx, |layout, _| layout.prefs.remember(&ws.id, None));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take().and_then(|palette| palette.upgrade())
            && palette.read(cx).is_open()
        {
            palette.update(cx, |palette, cx| palette.close(window, cx));
            return;
        }
        if !window.has_active_dialog(cx) {
            self.palette = Some(command_palette::open(
                &cx.entity(),
                self.active_repo(),
                window,
                cx,
            ));
        }
    }

    pub(crate) fn can_describe_active_pr(&self, cx: &App) -> bool {
        self.active_repo()
            .is_some_and(|view| view.read(cx).can_describe_pr())
    }

    pub(crate) fn active_pr_target(
        &self,
        cx: &App,
    ) -> Option<(gitwave_core::application::AppContext, String, String)> {
        if !self.can_describe_active_pr(cx) {
            return None;
        }
        let workspace = self.catalog.workspaces.get(self.workspace?)?;
        let repo = workspace.repos.get(self.active?)?;
        Some((
            self.catalog.context.clone(),
            workspace.id.clone(),
            repo.id.clone(),
        ))
    }

    pub(crate) fn active_repo(&self) -> Option<&Entity<RepoView>> {
        let workspace = self.catalog.workspaces.get(self.workspace?)?;
        self.sessions.get(&workspace.repos.get(self.active?)?.id)
    }

    fn open_settings(owner: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let target = settings::Target::General(owner.read(cx).settings_workspace());
        Self::show_settings(owner, target, window, cx);
    }

    fn open_workspace_ai(owner: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let view = owner.read(cx);
        if view.catalog.editable
            && let Some(workspace) = view.settings_workspace()
        {
            Self::show_settings(owner, settings::Target::WorkspaceAi(workspace), window, cx);
        }
    }

    fn settings_workspace(&self) -> Option<(String, String)> {
        self.catalog
            .workspaces
            .get(self.workspace?)
            .map(|workspace| (workspace.id.clone(), workspace.name.clone()))
    }

    fn show_settings(
        owner: &Entity<Self>,
        target: settings::Target,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = owner.read(cx);
        settings::open(
            view.catalog.context.clone(),
            view.auto_refresh.clone(),
            view.updates.clone(),
            view.layout.clone(),
            target,
            window,
            cx,
        );
    }

    fn open_about(owner: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let database = owner.read(cx).catalog.database.clone();
        about::open(&database, window, cx);
    }

    fn refresh_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.reprobe_selected_workspace(cx);
        if let Some(repo) = self.active_repo().cloned() {
            repo.update(cx, |repo, cx| repo.refresh_now(window, cx));
        } else {
            status::notice(locale::sync("refreshed"), true, cx);
        }
    }

    fn workspace_created(&mut self, workspace: Workspace, cx: &mut Context<Self>) {
        let index = self.catalog.workspaces.len();
        let position = self
            .catalog
            .workspaces
            .iter()
            .filter(|other| other.updated_at >= workspace.updated_at)
            .count();
        self.catalog.workspaces.push(workspace);
        self.menu.add_workspace(index, position, cx);
        self.select_workspace(index, cx);
    }

    pub(crate) fn activate_checkout(
        &mut self,
        workspace_id: &str,
        path: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self
            .catalog
            .workspaces
            .iter()
            .position(|workspace| workspace.id == workspace_id)
        else {
            return false;
        };
        if self.workspace != Some(index) {
            return false;
        }
        let Some(repo_index) = crate::worktree_panel::usable_checkout_index(
            self.catalog.workspaces[index]
                .repos
                .iter()
                .map(|repo| (repo.status, repo.path.as_str())),
            path,
        ) else {
            return false;
        };
        self.select_repo(repo_index, cx);
        true
    }

    /// Re-read repository presence after a checkout disappears.
    /// `list_repos` persists Active→Missing when the path no longer opens.
    pub(crate) fn refresh_repo_presence(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        if !self.catalog.editable {
            return;
        }
        if !self
            .catalog
            .workspaces
            .iter()
            .any(|workspace| workspace.id == workspace_id)
        {
            return;
        }
        let core = self.catalog.context.clone();
        let workspace_id = workspace_id.to_owned();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let listed =
                executor
                    .spawn({
                        let core = core.clone();
                        let workspace_id = workspace_id.clone();
                        async move {
                            gitwave_core::application::use_cases::list_repos(&core, workspace_id)
                        }
                    })
                    .await;
            let Ok(listed) = listed else {
                return;
            };
            _ = this.update(cx, |view, cx| {
                let Some(workspace) = view
                    .catalog
                    .workspaces
                    .iter_mut()
                    .find(|workspace| workspace.id == workspace_id)
                else {
                    return;
                };
                crate::worktree_panel::apply_listed_repos(&mut workspace.repos, &listed);
                cx.notify();
            });
        })
        .detach();
    }

    fn repositories_added(
        &mut self,
        workspace: &str,
        added: Vec<RepoRef>,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(last) = added.last() else {
            return;
        };
        let Some(index) = self
            .catalog
            .workspaces
            .iter()
            .position(|entry| entry.id == workspace)
        else {
            return;
        };
        let last_id = last.id.clone();
        let entry = &mut self.catalog.workspaces[index];
        entry.repos.extend(added);
        if self.workspace != Some(index) {
            return;
        }
        if !activate {
            cx.notify();
            return;
        }
        if self.opening.take().is_some() {
            self.layout.update(cx, |layout, _| {
                layout.prefs.remember(workspace, Some(&last_id));
            });
            self.select_workspace(index, cx);
        } else {
            let last_index = entry.repos.len() - 1;
            self.select_repo(last_index, cx);
        }
    }

    fn workspace_renamed(&mut self, renamed: RenamedWorkspace, cx: &mut Context<Self>) {
        if let Some(workspace) = self
            .catalog
            .workspaces
            .iter_mut()
            .find(|workspace| workspace.id == renamed.id)
        {
            workspace.name = renamed.name;
            workspace.updated_at = renamed.updated_at;
            self.menu.sort_by_last_update(&self.catalog.workspaces);
            cx.notify();
        }
    }

    fn workspace_removed(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(removed) = self
            .catalog
            .workspaces
            .iter()
            .position(|workspace| workspace.id == id)
        else {
            return;
        };
        let was_selected = self.workspace == Some(removed);
        let restart_loading =
            self.opening.is_some() && self.workspace.is_some_and(|index| index > removed);
        if was_selected {
            self.deactivate(cx);
        }
        if was_selected || restart_loading {
            self.opening = None;
        }
        self.workspace = self
            .workspace
            .and_then(|index| data::workspace_index_after_removal(index, removed));
        for repo in self.catalog.workspaces.remove(removed).repos {
            self.release_repo_session(&repo.id, cx);
        }
        self.menu.remove_workspace(removed);
        self.layout
            .update(cx, |layout, _| layout.prefs.forget_workspace(id));
        if cfg!(target_os = "macos") && was_selected {
            workspace_edit::native_menu(
                false,
                false,
                pr_dialog::MenuAvailability::default(),
                true,
                cx,
            );
        }
        if restart_loading && let Some(index) = self.workspace {
            self.select_workspace(index, cx);
        }
        cx.notify();
    }

    fn repository_removed(&mut self, workspace: &str, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self
            .catalog
            .workspaces
            .iter()
            .position(|ws| ws.id == workspace)
        else {
            return;
        };
        let Some(removed) = self.catalog.workspaces[index]
            .repos
            .iter()
            .position(|r| r.id == id)
        else {
            return;
        };
        let selected = self.workspace == Some(index);
        if selected && self.active == Some(removed) {
            self.deactivate(cx);
        }
        let ws = &mut self.catalog.workspaces[index];
        ws.repos.remove(removed);
        if ws.last_active_repo_id.as_deref() == Some(id) {
            ws.last_active_repo_id = None;
        }
        self.layout
            .update(cx, |layout, _| layout.prefs.forget_repo(workspace, id));
        self.release_repo_session(id, cx);
        if selected {
            self.opening = None;
            if let Some(active) = self.active.as_mut() {
                *active -= usize::from(*active > removed);
                self.repo_list
                    .reveal_when_ready(self.catalog.workspaces[index].repos[*active].id.clone());
            } else if self.catalog.workspaces[index].repos.is_empty() {
                self.layout
                    .update(cx, |layout, _| layout.prefs.remember(workspace, None));
            } else {
                self.select_workspace(index, cx);
            }
        }
        cx.notify();
    }

    fn repository_relinked(
        &mut self,
        workspace: &str,
        repo_id: &str,
        path: String,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace_index) = self
            .catalog
            .workspaces
            .iter()
            .position(|entry| entry.id == workspace)
        else {
            return;
        };
        let Some(index) = self.catalog.workspaces[workspace_index]
            .repos
            .iter()
            .position(|repo| repo.id == repo_id)
        else {
            return;
        };
        let selected = self.workspace == Some(workspace_index);
        let active = selected && self.active == Some(index);
        if active {
            self.deactivate(cx);
        }
        let repo = &mut self.catalog.workspaces[workspace_index].repos[index];
        repo.path = path;
        repo.status = RepoStatus::Active;
        repo.missing_since = None;
        self.release_repo_session(repo_id, cx);
        if selected {
            if self.opening.take().is_some() {
                self.select_workspace(workspace_index, cx);
            } else if let Some(next) = active.then_some(index).or_else(|| {
                self.active
                    .is_none()
                    .then(|| {
                        data::restored_repo(&self.catalog.workspaces[workspace_index].repos, None)
                    })
                    .flatten()
            }) {
                self.select_repo(next, cx);
            }
        }
        cx.notify();
    }

    fn release_repo_session(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(view) = self.sessions.remove(id) {
            // A background operation still needs its owner to settle and clear the status.
            status::retain_sync_owner(view.into(), cx);
        }
    }

    fn sync_native_menu(&self, cx: &App) {
        if cfg!(target_os = "macos") && self.catalog.editable {
            let branch = pr_dialog::MenuAvailability::for_repo(
                self.active_repo().map(|view| view.read(cx)),
                status::is_sync_busy(cx),
            );
            workspace_edit::native_menu(
                self.workspace.is_some(),
                self.active.is_some(),
                branch,
                true,
                cx,
            );
        }
    }

    fn deactivate(&mut self, cx: &mut Context<Self>) {
        let view = self.active_repo().cloned();
        self.active = None;
        self.sync_native_menu(cx);
        if let Some(view) = view {
            view.update(cx, |v, cx| v.deactivate(cx));
            if self.layout.read(cx).focused {
                self.layout.update(cx, |layout, cx| {
                    layout.focused = false;
                    cx.notify();
                });
            }
        }
    }

    fn select_repo(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.active == Some(index) {
            return;
        }
        let Some(workspace) = self.workspace else {
            return;
        };
        let ws = &self.catalog.workspaces[workspace];
        let repo = &ws.repos[index];
        if repo.status == RepoStatus::Missing {
            return;
        }
        self.deactivate(cx);
        let ws = &self.catalog.workspaces[workspace];
        let repo = &ws.repos[index];
        self.active = Some(index);
        self.repo_list.reveal_when_ready(repo.id.clone());
        self.layout.update(cx, |layout, _| {
            layout.prefs.remember(&ws.id, Some(&repo.id))
        });
        let view = self.sessions.entry(repo.id.clone()).or_insert_with(|| {
            let target = Repository {
                core: self.catalog.context.clone(),
                workspace: ws.id.clone(),
                repo: repo.id.clone(),
            };
            let label = repo
                .nickname
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or(&repo.path)
                .to_owned();
            let workbench = cx.weak_entity();
            let view = cx.new(|cx| {
                RepoView::new(
                    target,
                    label,
                    self.layout.clone(),
                    self.branch_disclosure.clone(),
                    workbench,
                    cx,
                )
            });
            let conflicts = view.read(cx).conflicts().clone();
            cx.observe(&conflicts, |_, _, cx| cx.notify()).detach();
            cx.observe(&view, |workbench, view, cx| {
                if workbench.active_repo() == Some(&view) {
                    cx.notify();
                }
            })
            .detach();
            view
        });
        view.update(cx, |v, cx| v.activate(cx));
        self.sync_native_menu(cx);
        for picker in &self.external_tools {
            picker.update(cx, |picker, cx| picker.detect_initial(cx));
        }
        cx.notify();
    }
}

fn toolbar_button(
    id: &'static str,
    label: &'static str,
    glyph: &str,
    disabled: bool,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(id)
        .accessibility_label(label)
        .disabled(disabled)
        .when(disabled, |button| button.opacity(0.4))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(crate::palette::text_secondary()))
        // Title-bar actions follow ActionBarButton: the hover fill is the
        // elevated surface, not the secondary row fill.
        .hover(|button| {
            button
                .bg(rgb(crate::palette::elevated()))
                .text_color(rgb(crate::palette::text_primary()))
        })
        // The web action bar paints no keyboard fill. A fixed blue stayed
        // #dbeaf7 under Tide and covered the title-bar surface.
        .child(history::icon(glyph, 14.))
        .when(!label.is_empty(), |button| button.child(label))
}

fn sync_count(count: u32) -> Div {
    div()
        .flex_1()
        .text_center()
        .children((count > 0).then(|| format!("({count})")))
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active_repo().cloned();
        let fetch_target = active.clone();
        let pull_target = active.clone();
        let push_target = active.clone();
        let stash_target = active.clone();
        let files_target = active.clone();
        let stash_draft = self.stash_draft.clone();
        let stash_disabled = !active
            .as_ref()
            .is_some_and(|view| view.read(cx).can_stash(cx));
        let sync_busy = status::is_sync_busy(cx);
        let branch_menu = pr_dialog::MenuAvailability::for_repo(
            active.as_ref().map(|view| view.read(cx)),
            sync_busy,
        );
        if cfg!(target_os = "macos") {
            let menu_key = (
                self.workspace.is_some(),
                active.is_some(),
                repository_add::fetch_menu_enabled(active.is_some(), sync_busy),
                branch_menu,
                workspace_edit::menu_epoch(),
            );
            if self.native_menu_key != Some(menu_key) {
                self.native_menu_key = Some(menu_key);
                workspace_edit::native_menu(
                    menu_key.0,
                    menu_key.1,
                    branch_menu,
                    self.catalog.editable,
                    cx,
                );
            }
        }
        let (ahead, behind) = active
            .as_ref()
            .and_then(|view| view.read(cx).tracking_counts())
            .unwrap_or_default();
        let branch_sync_disabled = !branch_menu.sync;
        let compact_toolbar = window.viewport_size().width <= px(1140.);
        let menu_tools = div()
            .min_w_0()
            .flex()
            .items_center()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(!cfg!(target_os = "macos"), |bar| {
                bar.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(workspace_edit::file_menu(
                            &self.file_action_focus,
                            window,
                            cx,
                        ))
                        .when(self.catalog.editable, |bar| {
                            bar.child(workspace_edit::menu(
                                &self.workspace_action_focus,
                                self.workspace.is_some(),
                                window,
                                cx,
                            ))
                            .child(repository_add::menu(
                                &self.repository_action_focus,
                                self.workspace.is_some(),
                                active.is_some(),
                                repository_add::fetch_menu_enabled(active.is_some(), sync_busy),
                                window,
                                cx,
                            ))
                            .child(pr_dialog::menu(
                                &self.branch_action_focus,
                                branch_menu,
                                window,
                                cx,
                            ))
                        }),
                )
            })
            .child(
                div()
                    .id("open-files-tooltip")
                    .flex_none()
                    .tooltip(|window, cx| {
                        Tooltip::new(locale::workspace("openFileManager.title")).build(window, cx)
                    })
                    .child(
                        toolbar_button(
                            "open-files",
                            if compact_toolbar {
                                ""
                            } else {
                                locale::workspace("openFileManager.label")
                            },
                            "folder-open",
                            files_target.is_none(),
                        )
                        .accessibility_label(locale::workspace("openFileManager.title"))
                        .rounded(px(6.))
                        .on_click(move |_, _, cx| {
                            if let Some(view) = &files_target {
                                view.update(cx, |repo, cx| repo.open_file_manager(cx));
                            }
                        }),
                    ),
            )
            .child(
                div().flex().items_center().gap_1().children(
                    self.external_tools
                        .iter()
                        .map(|picker| Picker::render(picker, active.as_ref(), cx)),
                ),
            );
        let repo_tools = div()
            .flex_none()
            .flex()
            .items_center()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(
                toolbar_button(
                    "stash",
                    locale::changes("stash", "title"),
                    "archive",
                    stash_disabled,
                )
                .accessibility_label(locale::changes("stash", "buttonTitle"))
                .mr(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(crate::palette::border()))
                .on_click(move |_, window, cx| {
                    if let Some(target) = &stash_target
                        && target.read(cx).can_stash(cx)
                        && !window.has_active_dialog(cx)
                    {
                        stash_dialog::open(target.downgrade(), stash_draft.clone(), window, cx);
                    }
                }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(crate::palette::border()))
                    .child(
                        toolbar_button(
                            "fetch",
                            locale::sync("fetch"),
                            "arrow-down-up",
                            fetch_target.is_none() || sync_busy,
                        )
                        .rounded_l(px(6.))
                        .on_click(move |_, window, cx| {
                            if let Some(view) = &fetch_target {
                                view.update(cx, |repo, cx| repo.fetch(window, cx));
                            }
                        }),
                    )
                    .child(
                        toolbar_button(
                            "pull",
                            locale::sync("pull"),
                            "arrow-down",
                            branch_sync_disabled,
                        )
                        .w(px(if compact_toolbar { 66. } else { 102. }))
                        .border_l_1()
                        .border_color(rgb(crate::palette::border()))
                        .child(sync_count(behind))
                        .on_click(move |_, window, cx| {
                            if let Some(view) = &pull_target {
                                view.update(cx, |repo, cx| repo.open_pull(window, cx));
                            }
                        }),
                    )
                    .child(
                        toolbar_button(
                            "push",
                            locale::sync("push"),
                            "arrow-up",
                            branch_sync_disabled,
                        )
                        .w(px(if compact_toolbar { 68. } else { 108. }))
                        .rounded_r(px(6.))
                        .border_l_1()
                        .border_color(rgb(crate::palette::border()))
                        .child(sync_count(ahead))
                        .on_click(move |_, window, cx| {
                            if let Some(view) = &push_target {
                                view.update(cx, |repo, cx| repo.open_push(window, cx));
                            }
                        }),
                    ),
            );
        let toolbar = div()
            .size_full()
            .min_w_0()
            .flex()
            .items_center()
            .px_2()
            .child(menu_tools)
            .child(div().flex_1())
            .child(repo_tools);
        let close_owner = cx.entity().downgrade();
        let title_bar = if window.is_fullscreen() {
            div()
                .h(px(40.))
                .flex_none()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(toolbar)
                .into_any_element()
        } else {
            TitleBar::new()
                .h(px(40.))
                .pl(px(if cfg!(target_os = "macos") { 70. } else { 0. }))
                .bg(cx.theme().background)
                .border_color(cx.theme().border)
                .on_close_window(move |_, window, cx| {
                    quit_confirm::defer_request(close_owner.clone(), window, cx);
                })
                .child(toolbar)
                .into_any_element()
        };
        let merge_banner = active
            .as_ref()
            .and_then(|view| conflicts::banner(view.read(cx).conflicts(), cx));
        let rebase_controls = active
            .as_ref()
            .and_then(|view| view.read(cx).render_rebase_controls(view.clone(), cx));
        let workbench_menu = if window.has_active_dialog(cx) {
            if let Some(view) = &active {
                view.update(cx, |view, cx| {
                    view.clear_history_menu(cx);
                    view.clear_remote_menu(cx);
                });
            }
            None
        } else {
            active
                .as_ref()
                .and_then(|view| view.read(cx).render_workbench_menu(cx))
        };
        let repo_menu = if window.has_active_dialog(cx) {
            self.repo_list.clear_menu();
            self.repo_list.cancel_drag();
            None
        } else {
            self.render_repo_menu(cx)
        };
        let (sans_font, text_size) = {
            let prefs = &self.layout.read(cx).prefs;
            let sans = prefs.appearance("gitwave-font-sans").map(str::to_owned);
            let size = prefs
                .appearance("gitwave-font-sans-size")
                .and_then(|value| value.parse().ok());
            (sans, crate::fonts::ui_text_size(size))
        };
        let main = match &active {
            Some(view) => view.clone().into_any_element(),
            None => empty::workbench(self, cx).into_any_element(),
        };
        let body = if self.layout.read(cx).sidebar_hidden {
            main
        } else {
            let navigation = match &active {
                Some(view) if view.read(cx).conflicts().read(cx).is_open() => None,
                Some(view) => Some(view.update(cx, |repo, cx| repo.navigation(cx))),
                None => Some(empty::navigation(self, cx)),
            };
            let sidebar = self.sidebar(window, cx).children(navigation);
            split::panes(
                split::Divider::Navigator,
                &self.layout,
                sidebar,
                main,
                window,
                cx,
            )
            .into_any_element()
        };
        let branch = active
            .as_ref()
            .and_then(|view| view.read(cx).status_branch());
        let footer = status::footer(branch, cx);
        div()
            .size_full()
            .track_focus(&self.workbench_focus)
            .capture_key_down(cx.listener(|workbench, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                let primary = if cfg!(target_os = "macos") {
                    key.modifiers.platform
                } else {
                    key.modifiers.control
                };
                if primary && key.key == "r" && !window.has_active_dialog(cx) {
                    // X11 can report repeated presses without setting is_held.
                    if !std::mem::replace(&mut workbench.refresh_key_down, true) && !event.is_held {
                        workbench.refresh_repository(window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .capture_key_up(cx.listener(|workbench, event: &KeyUpEvent, _, _| {
                if event.keystroke.key == "r" {
                    workbench.refresh_key_down = false;
                }
            }))
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            // The reference document aligns English and Chinese UI text to the left.
            // Keep the Kit input widget’s locale-sensitive cursor movement.
            .text_left()
            .text_size(px(text_size))
            .when_some(sans_font, |root, name| root.font(crate::fonts::sans(&name)))
            .text_color(rgb(crate::palette::text_primary()))
            .child(title_bar)
            .children(merge_banner)
            .children(rebase_controls)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(rgb(crate::palette::panel()))
                    .child(body),
            )
            .child(footer)
            .children(self.workspace_menu_backdrop(cx))
            .children(workbench_menu)
            .children(repo_menu)
    }
}

fn register_workbench_action<A: Action>(
    owner: &Entity<Workbench>,
    window: &Window,
    cx: &mut App,
    run: fn(&Entity<Workbench>, &mut Window, &mut App),
) {
    register_window_action::<A>(owner, window, cx, false, run);
}

fn register_application_action<A: Action>(
    owner: &Entity<Workbench>,
    window: &Window,
    cx: &mut App,
    run: fn(&Entity<Workbench>, &mut Window, &mut App),
) {
    register_window_action::<A>(owner, window, cx, cfg!(target_os = "macos"), run);
}

fn register_window_action<A: Action>(
    owner: &Entity<Workbench>,
    window: &Window,
    cx: &mut App,
    allow_inactive_window: bool,
    run: fn(&Entity<Workbench>, &mut Window, &mut App),
) {
    let handle = window.window_handle();
    let owner = owner.downgrade();
    cx.on_action(move |_: &A, cx| {
        let active = cx.active_window();
        // The macOS application menu remains usable when its only window is minimized.
        let needs_activation = allow_inactive_window && active.is_none();
        if active != Some(handle) && !needs_activation {
            return;
        }
        let owner = owner.clone();
        cx.defer(move |cx| {
            _ = handle.update(cx, |_, window, cx| {
                if let Some(owner) = owner.upgrade() {
                    if needs_activation {
                        window.activate_window();
                    }
                    run(&owner, window, cx);
                }
            });
        });
    });
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let default_profile = if cfg!(feature = "stable-bundle") {
        "--stable-profile"
    } else {
        "--preview-profile"
    };
    let target = args.next().unwrap_or_else(|| default_profile.into());
    anyhow::ensure!(
        args.next().is_none(),
        "Expected one Workspace database path, --preview-profile, or --stable-profile"
    );
    let stable_profile = target == "--stable-profile";
    let update_channel = if stable_profile {
        Some(update_check::Channel::Stable)
    } else if target == "--preview-profile" {
        Some(update_check::Channel::Preview)
    } else {
        None
    };
    let (catalog, database) = if stable_profile {
        data::open_stable_profile().context("Open stable GitWave profile")?
    } else if target == "--preview-profile" {
        data::open_profile().context("Open private GitWave preview profile")?
    } else {
        let database = PathBuf::from(target);
        let catalog = data::open(&database)
            .with_context(|| format!("Open Workspace database {}", database.display()))?;
        (catalog, database)
    };
    match gitwave_core::application::use_cases::get_proxy_settings(&catalog.context) {
        Ok(proxy) => gitwave_core::infrastructure::proxy::apply_settings(&proxy),
        Err(error) => eprintln!("Open GitWave proxy settings: {error}"),
    }
    let prefs = match preferences::Preferences::load(&database, stable_profile) {
        Ok(mut prefs) => {
            match prefs.import_saved_webview_export() {
                Ok(Some(report)) if report.applied > 0 => eprintln!(
                    "Imported {} WebView preferences ({} already present, {} skipped)",
                    report.applied, report.kept, report.skipped
                ),
                Ok(_) => {}
                Err(error) => eprintln!("Import WebView preferences: {error:#}"),
            }
            prefs
        }
        Err(error) => {
            eprintln!("Open GPUI preferences: {error}");
            preferences::Preferences::default()
        }
    };
    if let Err(error) = auto_refresh::import_if_absent(
        &catalog
            .context
            .app_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        &prefs,
    ) {
        eprintln!("Import WebView auto refresh: {error}");
    }
    if let Err(error) = update_check::import_if_absent(
        &catalog
            .context
            .app_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        &prefs,
    ) {
        eprintln!("Import WebView auto update: {error}");
    }
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .with_restart_arguments(std::env::args_os().skip(1).collect())
        .run(move |cx| {
            prefs.apply_launch(cx);
            let palette_shortcut = prefs
                .appearance("gitwave.palette-shortcut")
                .map(str::to_owned);
            gpui_kit::init(cx);
            application_menu::init(cx);
            branch_metadata::init(cx);
            branch_switch::init(cx);
            conflicts::init(cx);
            context_menu::init(cx);
            gitignore_editor::init(cx);
            ui::init(cx);
            status::init(cx);
            tag_manager::init(cx);
            workspace_menu::init(cx);
            command_palette::init(cx, palette_shortcut.as_deref());
            settings::init(cx);
            if cfg!(target_os = "macos") {
                workspace_edit::init_native_menu_actions(cx);
                workspace_edit::native_menu(
                    false,
                    false,
                    pr_dialog::MenuAvailability::default(),
                    catalog.editable,
                    cx,
                );
            }
            fonts::register(cx).expect("register bundled workbench fonts");
            crate::palette::install(cx);
            let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1024.), px(768.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(
                        if stable_profile {
                            "GitWave"
                        } else {
                            "GitWave · GPUI Preview"
                        }
                        .into(),
                    ),
                    traffic_light_position: Some(point(px(14.), px(10.))),
                    ..TitleBar::title_bar_options()
                }),
                window_decorations: Some(WindowDecorations::Client),
                app_id: Some(
                    if stable_profile {
                        "desktop.gitwave.work"
                    } else {
                        "desktop.gitwave.work.gpui-preview"
                    }
                    .into(),
                ),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let layout = cx.new(|_| split::Layout {
                    prefs,
                    ..Default::default()
                });
                let workbench = cx.new(|cx| {
                    let workbench = Workbench::new(catalog, layout, update_channel, cx);
                    let present = |workbench: &mut Workbench,
                                   window: &mut Window,
                                   cx: &mut Context<Workbench>| {
                        if !window.has_active_dialog(cx) {
                            update_check::present_pending(&workbench.updates, window, cx);
                        }
                    };
                    cx.observe_in(
                        &workbench.updates,
                        window,
                        move |workbench, _, window, cx| {
                            present(workbench, window, cx);
                        },
                    )
                    .detach();
                    cx.on_focus_in(&workbench.workbench_focus, window, present)
                        .detach();
                    cx.on_focus_lost(window, |workbench, window, cx| {
                        if !window.has_active_dialog(cx)
                            && window
                                .focused(cx)
                                .is_none_or(|focus| !focus.is_rendered(window))
                        {
                            workbench.workbench_focus.focus(window, cx);
                        }
                    })
                    .detach();
                    cx.observe_window_activation(window, |workbench, window, _| {
                        if !window.is_window_active() {
                            workbench.refresh_key_down = false;
                        }
                    })
                    .detach();
                    cx.observe_window_appearance(window, |workbench, _, cx| {
                        let theme = workbench.layout.read(cx).prefs.appearance("gitwave-theme");
                        if palette::use_theme(theme, cx) {
                            palette::install(cx);
                            cx.refresh_windows();
                        }
                    })
                    .detach();
                    workbench
                });
                workbench.read(cx).workbench_focus.clone().focus(window, cx);
                register_workbench_action::<command_palette::Toggle>(
                    &workbench,
                    window,
                    cx,
                    |owner, window, cx| {
                        owner.update(cx, |workbench, cx| workbench.toggle_palette(window, cx));
                    },
                );
                register_application_action::<settings::Open>(
                    &workbench,
                    window,
                    cx,
                    Workbench::open_settings,
                );
                register_application_action::<about::Open>(
                    &workbench,
                    window,
                    cx,
                    Workbench::open_about,
                );
                register_application_action::<update_check::Check>(
                    &workbench,
                    window,
                    cx,
                    update_check::from_menu,
                );
                register_application_action::<quit_confirm::Request>(
                    &workbench,
                    window,
                    cx,
                    quit_confirm::request,
                );
                let owner = workbench.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    quit_confirm::defer_request(owner.clone(), window, cx);
                    false
                });
                register_workbench_action::<workspace_edit::NewWorkspace>(
                    &workbench,
                    window,
                    cx,
                    workspace_edit::open_create,
                );
                register_workbench_action::<workspace_edit::RenameWorkspace>(
                    &workbench,
                    window,
                    cx,
                    workspace_edit::open_rename,
                );
                register_workbench_action::<workspace_edit::OpenWorkspaceAi>(
                    &workbench,
                    window,
                    cx,
                    Workbench::open_workspace_ai,
                );
                register_workbench_action::<workspace_edit::ExportWorkspace>(
                    &workbench,
                    window,
                    cx,
                    workspace_transfer::open_export,
                );
                register_workbench_action::<workspace_edit::ImportWorkspace>(
                    &workbench,
                    window,
                    cx,
                    workspace_transfer::open_import,
                );
                register_workbench_action::<workspace_edit::DeleteWorkspace>(
                    &workbench,
                    window,
                    cx,
                    catalog_remove::open_workspace,
                );
                register_workbench_action::<repository_add::AddLocalRepositories>(
                    &workbench,
                    window,
                    cx,
                    repository_add::open,
                );
                register_workbench_action::<repository_add::InitializeRepository>(
                    &workbench,
                    window,
                    cx,
                    repository_add::open_init,
                );
                register_workbench_action::<repository_clone::CloneRepository>(
                    &workbench,
                    window,
                    cx,
                    repository_clone::open,
                );
                register_workbench_action::<repository_add::FetchRepository>(
                    &workbench,
                    window,
                    cx,
                    repository_add::fetch_from_menu,
                );
                register_workbench_action::<hooks_dialog::OpenHooks>(
                    &workbench,
                    window,
                    cx,
                    hooks_dialog::from_menu,
                );
                register_workbench_action::<lfs_dialog::OpenLfs>(
                    &workbench,
                    window,
                    cx,
                    lfs_dialog::from_menu,
                );
                register_workbench_action::<worktree_dialog::CreateWorktree>(
                    &workbench,
                    window,
                    cx,
                    worktree_dialog::from_menu,
                );
                register_workbench_action::<pr_dialog::NewBranch>(
                    &workbench,
                    window,
                    cx,
                    pr_dialog::from_new,
                );
                register_workbench_action::<pr_dialog::PullBranch>(
                    &workbench,
                    window,
                    cx,
                    pr_dialog::from_pull,
                );
                register_workbench_action::<pr_dialog::PushBranch>(
                    &workbench,
                    window,
                    cx,
                    pr_dialog::from_push,
                );
                register_workbench_action::<pr_dialog::OpenPr>(
                    &workbench,
                    window,
                    cx,
                    pr_dialog::from_menu,
                );
                register_workbench_action::<pr_dialog::OpenPrPreview>(
                    &workbench,
                    window,
                    cx,
                    pr_dialog::from_preview,
                );
                workbench
            })
            .expect("open preview window");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
    Ok(())
}
