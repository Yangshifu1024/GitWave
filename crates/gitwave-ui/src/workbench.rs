use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use gitwave_core::application::desktop_services::{
    DiffPreview, history_timestamp, stored_repositories,
};
use gitwave_core::application::use_cases::{list_repos, relink_repo, remove_repo, reorder_repos};
use gitwave_core::application::{
    AppContext, create_workspace, delete_workspace, rename_workspace, set_active_repo,
};
use gitwave_core::domain::branch::BranchInfo;
use gitwave_core::domain::error_codes::git::HISTORY_CURSOR_EXPIRED;
use gitwave_core::domain::history::{CommitDetails, CommitSummary};
use gitwave_core::domain::history_graph::route;
use gitwave_core::domain::workspace::{RepoRef, RepoStatus, Workspace};
use nsh_base::{
    SelectValue, Tree, TreeApi, TreeEntry, TreeItem, button, menu_item, menu_separator, theme, tree,
};
use nsh_core::element::{
    Spawned, after_answer, batch, component_ref,
    desktop::{MenuItem, set_application_menu},
    on_key,
};
use nsh_core::file_dialog::OpenDialog;
use nsh_core::prelude::*;
use nsh_core::t;

use crate::{
    ai_preview::AiPreview,
    branches, catalog, changes,
    history_search::HistorySearch,
    history_view,
    layout::{Divider, Layout},
    palette_actions::{self, Outcome},
    sync::{Action as SyncAction, Sync},
    ui::theme_class,
    updater_feedback::Updates,
};
use gitwave_core::application::use_cases::ai_preview::AiTask;

#[derive(Clone, Copy)]
struct Workbench {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    layout: Layout,
    workspaces: Signal<Vec<Workspace>>,
    active_workspace: Signal<Option<SharedString>>,
    active_repository: Signal<Option<RepoRef>>,
    show_changes: Signal<bool>,
    changes_repositories: Stored<HashSet<String>>,
    branches: Signal<Vec<BranchInfo>>,
    resources: Signal<catalog::SidebarResources>,
    commits: Signal<Vec<CommitSummary>>,
    history_cursor: Signal<Option<String>>,
    selected_commit: Signal<Option<String>>,
    locating_commit: Signal<Option<String>>,
    details: Signal<Option<CommitDetails>>,
    selected_file: Signal<Option<SharedString>>,
    file_items: Signal<Vec<TreeItem>>,
    file_tree_selection: Signal<Option<SharedString>>,
    expanded_files: Signal<Vec<SharedString>>,
    diff: Signal<Option<DiffPreview>>,
    split: Signal<bool>,
    status: Signal<SharedString>,
    loading_more: Signal<bool>,
    git_busy: Signal<bool>,
    updates: Updates,
    adding_repository: Signal<bool>,
    repository_editor: Signal<Option<RepoRef>>,
    repository_confirm_remove: Signal<bool>,
    repository_edit_path: Signal<String>,
    repository_edit_error: Signal<Option<SharedString>>,
    new_workspace_open: Signal<bool>,
    workspace_delete_requested: Signal<bool>,
    renaming_workspace: Signal<Option<String>>,
    new_workspace_name: Signal<String>,
    workspace_dialog_error: Signal<Option<SharedString>>,
    creating_workspace: Signal<bool>,
    workspace_request: Signal<u64>,
    repository_request: Signal<u64>,
    selections: Stored<HashMap<Option<String>, Arc<Selection>>>,
    commit_request: Signal<u64>,
    file_request: Signal<u64>,
}

#[derive(Default)]
struct Selection {
    latest: AtomicU64,
    write: Mutex<()>,
}

enum RepositoryEdit {
    Relink(String),
    Remove,
    Reorder(Vec<String>),
}

#[derive(Clone, Copy)]
struct DesktopMenus {
    settings: crate::settings::Settings,
    transfer: crate::workspace_transfer::Transfer,
    hooks: crate::hooks::Hooks,
    lfs: crate::lfs::Lfs,
    add: crate::repository_add::AddRepositories,
    setup: crate::repository_setup::RepositorySetup,
    palette: CommandPalette,
    about: Signal<bool>,
    sync: Sync,
    stashes: crate::stashes::Stashes,
    tags: crate::tags::Tags,
    worktrees: crate::worktrees::Worktrees,
    submodules: crate::submodules::Submodules,
    branch_actions: branches::Branches,
    changes: changes::Changes,
    external: crate::external_tools::ExternalTools,
    health: crate::health::Health,
    pr: crate::pr_description::PrDescription,
}

#[derive(Clone, Copy)]
struct CommandPalette {
    search: HistorySearch,
    error: Signal<Option<SharedString>>,
    running: Signal<bool>,
    preview: AiPreview,
    explanation: AiPreview,
}

impl CommandPalette {
    fn new(state: Workbench) -> Self {
        let palette = Self {
            search: HistorySearch::new(state.active_repository),
            error: signal(None),
            running: signal(false),
            preview: AiPreview::new(state.active_repository),
            explanation: AiPreview::new(state.active_repository),
        };
        effect(move || {
            state.active_repository.with(|_| {});
            palette.error.set(None);
            palette.preview.close();
            palette.explanation.close();
        });
        palette
    }

    fn close(self) {
        self.search.close();
        self.error.set(None);
        self.preview.close();
    }

    fn ask(self, state: Workbench) {
        let query = self.search.query();
        let Some((context, repo)) = state
            .context
            .get_untracked()
            .zip(state.active_repository.get_untracked())
        else {
            return;
        };
        if !query.trim().is_empty() && repo.status == RepoStatus::Active {
            self.error.set(None);
            self.preview.open(
                context,
                repo,
                AiTask::Palette {
                    query: query.trim().to_owned(),
                },
            );
        }
    }

    fn run(self, state: Workbench, sync: Sync, changes: changes::Changes) {
        let Some(intent) = self.preview.intent() else {
            return;
        };
        if self.running.get_untracked() || state.git_busy.get_untracked() || intent.action == "none"
        {
            return;
        }
        let Some((context, repo)) = state
            .context
            .get_untracked()
            .zip(state.active_repository.get_untracked())
        else {
            return;
        };
        if intent.action == "fetch_remotes" {
            self.close();
            let _ = sync.fetch_selected(move || state.refresh_view(changes));
            return;
        }
        let writes = intent.requires_confirm;
        self.error.set(None);
        self.running.set(true);
        if writes {
            state.git_busy.set(true);
        }
        crate::ui::spawn_for(state.owner, async move {
            let target = repo.clone();
            let operation_context = context.clone();
            let result =
                blocking(move || palette_actions::apply(&operation_context, &target, &intent))
                    .await;
            self.running.set(false);
            if writes {
                state.git_busy.set(false);
            }
            if !state
                .active_repository
                .with_untracked(|selected| selected.as_ref() == Some(&repo))
            {
                return;
            }
            let outcome = match result {
                Ok(Ok(outcome)) => outcome,
                Ok(Err(error)) => {
                    self.error
                        .set(Some(crate::locale::error_message(&error).into()));
                    return;
                }
                Err(error) => {
                    self.error.set(Some(error.to_string().into()));
                    return;
                }
            };
            self.close();
            match outcome {
                Outcome::Locate(sha) => {
                    state.locate_commit(sha);
                }
                Outcome::Explain(sha) => {
                    self.explanation.open(context, repo, AiTask::Commit { sha })
                }
                outcome => {
                    state.refresh_history();
                    changes.refresh(Some(repo), true);
                    if let Some(notice) = palette_actions::notice(outcome) {
                        state.status.set(notice.into());
                    }
                }
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DesktopCommand {
    About,
    Settings,
    Updates,
    NewWorkspace,
    RenameWorkspace,
    DeleteWorkspace,
    ImportWorkspace,
    ExportWorkspace,
    AddRepositories,
    InitRepository,
    CloneRepository,
    Worktrees,
    NewBranch,
    Refresh,
    Fetch,
    Pull,
    Push,
    Hooks,
    Lfs,
    Health,
    PrDescription,
    PrPreview,
    OpenFolder,
    ChooseTerminal,
    ChooseEditor,
    History,
    Changes,
    Navigator,
    Palette,
}

type MenuCommand = (DesktopCommand, &'static str, &'static str);

const MENU_GROUPS: &[(&str, &[MenuCommand])] = &[
    (
        "GitWave",
        &[
            (DesktopCommand::About, "about", "about.title"),
            (DesktopCommand::Settings, "settings", "menu.app.settings"),
            (
                DesktopCommand::Updates,
                "updates",
                "menu.file.checkUpdates.label",
            ),
        ],
    ),
    (
        "menu.menus.workspace",
        &[
            (
                DesktopCommand::NewWorkspace,
                "workspace.new",
                "menu.workspace.new.text",
            ),
            (
                DesktopCommand::RenameWorkspace,
                "workspace.rename",
                "menu.workspace.rename.text",
            ),
            (
                DesktopCommand::ImportWorkspace,
                "workspace.import",
                "menu.workspace.import.text",
            ),
            (
                DesktopCommand::ExportWorkspace,
                "workspace.export",
                "menu.workspace.export.text",
            ),
            (
                DesktopCommand::DeleteWorkspace,
                "workspace.delete",
                "menu.workspace.delete.text",
            ),
        ],
    ),
    (
        "menu.menus.repository",
        &[
            (
                DesktopCommand::AddRepositories,
                "repository.add",
                "menu.repository.add.text",
            ),
            (
                DesktopCommand::Fetch,
                "repository.fetch",
                "palette.command.fetchRemote",
            ),
            (
                DesktopCommand::Refresh,
                "repository.refresh",
                "common.refresh",
            ),
            (
                DesktopCommand::InitRepository,
                "repository.init",
                "menu.repository.init.text",
            ),
            (
                DesktopCommand::CloneRepository,
                "repository.clone",
                "menu.repository.clone.text",
            ),
            (
                DesktopCommand::Hooks,
                "repository.hooks",
                "repo.hooks.title",
            ),
            (DesktopCommand::Lfs, "repository.lfs", "repo.lfs.title"),
            (
                DesktopCommand::Worktrees,
                "repository.worktrees",
                "menu.repository.worktreeNew.text",
            ),
            (
                DesktopCommand::Health,
                "repository.health",
                "app.sidebar.health",
            ),
            (
                DesktopCommand::OpenFolder,
                "repository.folder",
                "menu.repository.openFolder",
            ),
            (
                DesktopCommand::ChooseTerminal,
                "repository.terminal",
                "menu.repository.openTerminal",
            ),
            (
                DesktopCommand::ChooseEditor,
                "repository.editor",
                "menu.repository.openEditor",
            ),
        ],
    ),
    (
        "menu.menus.branch",
        &[
            (
                DesktopCommand::NewBranch,
                "branch.new",
                "menu.branch.new.text",
            ),
            (
                DesktopCommand::Pull,
                "branch.pull",
                "menu.branch.pull.label",
            ),
            (
                DesktopCommand::Push,
                "branch.push",
                "menu.branch.push.label",
            ),
            (
                DesktopCommand::PrPreview,
                "branch.pr-preview",
                "ai.preview.pr",
            ),
            (
                DesktopCommand::PrDescription,
                "branch.pr-description",
                "commits.pr.title",
            ),
        ],
    ),
    (
        "menu.menus.view",
        &[
            (
                DesktopCommand::History,
                "view.history",
                "app.workbench.history",
            ),
            (
                DesktopCommand::Changes,
                "view.changes",
                "app.workbench.changes",
            ),
            (
                DesktopCommand::Navigator,
                "view.navigator",
                "menu.view.showNavigator",
            ),
            (
                DesktopCommand::Palette,
                "view.palette",
                "menu.view.commandPalette",
            ),
        ],
    ),
];

fn menu_title(key: &str) -> String {
    if key == "GitWave" {
        if cfg!(target_os = "macos") {
            key.to_owned()
        } else {
            t!("menu.menus.file")
        }
    } else {
        t!(key)
    }
}

/// Undo, Cut, Copy, Paste and Select All.
///
/// The desktop host only turns a role into a key equivalent when the item
/// already carries that role's shortcut. Roles it inserts itself (because
/// the app menu left them out) keep an empty shortcut, so macOS never binds
/// Command-C / Command-V and text fields stop answering them. Building the
/// Edit menu here lets menu decoding attach those shortcuts.
fn edit_menu() -> MenuItem {
    use nsh_core::desktop::MenuRole;
    MenuItem::submenu(
        menu_title("menu.menus.edit"),
        [
            MenuItem::role(MenuRole::Undo),
            MenuItem::role(MenuRole::Redo),
            MenuItem::separator(),
            MenuItem::role(MenuRole::Cut),
            MenuItem::role(MenuRole::Copy),
            MenuItem::role(MenuRole::Paste),
            MenuItem::role(MenuRole::SelectAll),
        ],
    )
}

impl DesktopCommand {
    fn enabled(self, state: Workbench) -> bool {
        let catalog_ready = state.context.with(Option::is_some);
        match self {
            Self::Settings => catalog_ready,
            Self::NewWorkspace | Self::ImportWorkspace => {
                catalog_ready && !state.creating_workspace.get()
            }
            Self::RenameWorkspace | Self::ExportWorkspace => {
                catalog_ready
                    && !state.creating_workspace.get()
                    && state.active_workspace.with(Option::is_some)
            }
            Self::Refresh => {
                catalog_ready
                    && !state.repository_edits_busy()
                    && state.active_workspace.with(Option::is_some)
            }
            Self::DeleteWorkspace => {
                catalog_ready
                    && !state.repository_edits_busy()
                    && state.active_workspace.with(Option::is_some)
            }
            Self::AddRepositories => catalog_ready && !state.adding_repository.get(),
            Self::InitRepository | Self::CloneRepository => {
                state.active_workspace.with(Option::is_some)
                    && !state.adding_repository.get()
                    && !state.git_busy.get()
            }
            Self::Hooks | Self::Lfs | Self::Worktrees => {
                state.active_repository.with(Option::is_some) && !state.git_busy.get()
            }
            Self::Fetch | Self::Pull | Self::Push | Self::NewBranch => {
                !state.git_busy.get()
                    && state.active_repository.with(|repo| {
                        repo.as_ref()
                            .is_some_and(|repo| repo.status == RepoStatus::Active)
                    })
                    && (matches!(self, Self::Fetch | Self::NewBranch)
                        || state
                            .branches
                            .with(|branches| branches.iter().any(|branch| branch.is_current)))
            }
            Self::OpenFolder | Self::ChooseTerminal | Self::ChooseEditor => {
                state.active_repository.with(Option::is_some)
            }
            Self::Health | Self::PrDescription | Self::PrPreview => {
                catalog_ready
                    && state.active_repository.with(|repo| {
                        repo.as_ref()
                            .is_some_and(|repo| repo.status == RepoStatus::Active)
                    })
            }
            Self::Updates => !state.updates.busy(),
            Self::About | Self::History | Self::Changes | Self::Navigator | Self::Palette => true,
        }
    }
}

impl DesktopMenus {
    fn title_menus(
        self,
        state: Workbench,
        close_request: Signal<u64>,
        compact: impl Fn() -> bool + Copy + 'static,
    ) -> impl IntoElement {
        let entry_class = theme_class(
            "cursor-pointer disabled:cursor-default rounded-sm px-3 py-1.5 hover:bg-accent focus:bg-accent focus:text-accent-foreground disabled:opacity-40",
            "cursor-pointer disabled:cursor-default rounded-[4px] px-3 py-1.5 hover:bg-primary hover:text-primary-foreground focus:bg-primary focus:text-primary-foreground disabled:text-muted-foreground",
        );
        view().flex_row().items_center().children(
            MENU_GROUPS
                .iter()
                .copied()
                .filter(|(title, _)| *title != "menu.menus.view")
                .map(move |(title, entries)| {
                    crate::chrome::popup_menu()
                        .trigger(
                            crate::chrome::toolbar_button(compact, || false)
                                .child(text(move || menu_title(title))),
                        )
                        .children(entries.iter().map(move |&(command, _, label)| {
                            menu_item()
                                .app_class(entry_class)
                                .disabled(move || !command.enabled(state))
                                .on_select(move || self.execute(command, state))
                                .child(text(move || t!(label)))
                        }))
                        .child((title == "GitWave").then(|| {
                            view()
                                .child(menu_separator().app_class("my-1 h-px bg-border"))
                                .child(
                                    menu_item()
                                        .app_class(entry_class)
                                        .on_select(move || {
                                            close_request.update(|request| {
                                                *request = request.wrapping_add(1)
                                            })
                                        })
                                        .child(text(|| t!("menu.file.quit.label"))),
                                )
                        }))
                }),
        )
    }

    fn register(self, state: Workbench) {
        effect(move || {
            let changes = state.show_changes.get();
            let navigator = state.layout.navigator_visible.get();
            let mut menus = MENU_GROUPS
                .iter()
                .map(|(title, entries)| {
                    let mut items: Vec<_> = entries
                        .iter()
                        .map(|&(command, _, label)| {
                            let item = MenuItem::new(t!(label))
                                .disabled(!command.enabled(state))
                                .on_select(move || self.execute(command, state));
                            match command {
                                DesktopCommand::History => item.checked(!changes),
                                DesktopCommand::Changes => item.checked(changes),
                                DesktopCommand::Navigator => item.checked(navigator),
                                _ => item,
                            }
                        })
                        .collect();
                    if *title == "GitWave" {
                        use nsh_core::desktop::MenuRole;
                        if cfg!(target_os = "macos") {
                            items.push(MenuItem::separator());
                            items.extend(
                                [MenuRole::Hide, MenuRole::HideOthers, MenuRole::ShowAll]
                                    .map(MenuItem::role),
                            );
                        }
                        items.push(MenuItem::separator());
                        items.push(if cfg!(target_os = "macos") {
                            MenuItem::role(MenuRole::Quit)
                        } else {
                            MenuItem::role(MenuRole::Quit).label(t!("menu.file.quit.label"))
                        });
                    }
                    MenuItem::submenu(menu_title(title), items)
                })
                .collect::<Vec<_>>();
            // After the app menu (File on Windows and Linux).
            menus.insert(1, edit_menu());
            set_application_menu(menus);
        });
    }

    fn execute(self, command: DesktopCommand, state: Workbench) {
        if !command.enabled(state) {
            return;
        }
        match command {
            DesktopCommand::About => self.about.set(true),
            DesktopCommand::Settings => self.settings.open(),
            DesktopCommand::Updates => self.settings.check_for_updates(),
            DesktopCommand::NewWorkspace => state.open_new_workspace(),
            DesktopCommand::RenameWorkspace => state.open_workspace_editor(false),
            DesktopCommand::DeleteWorkspace => state.open_workspace_editor(true),
            DesktopCommand::ImportWorkspace => self.transfer.open_import(),
            DesktopCommand::ExportWorkspace => state.open_workspace_export(self.transfer),
            DesktopCommand::AddRepositories => self.add.open(),
            DesktopCommand::InitRepository => self.setup.open_init(),
            DesktopCommand::CloneRepository => self.setup.open_clone(),
            DesktopCommand::Worktrees => self.worktrees.open(true),
            DesktopCommand::NewBranch => self.branch_actions.open_new(),
            DesktopCommand::Refresh => state.refresh_workbench(self.sync, self.changes),
            DesktopCommand::Fetch => {
                let _ = self
                    .sync
                    .fetch_selected(move || state.refresh_view(self.changes));
            }
            DesktopCommand::Pull => self.sync.configure(SyncAction::Pull),
            DesktopCommand::Push => self.sync.configure(SyncAction::Push),
            DesktopCommand::Hooks => self.hooks.open(),
            DesktopCommand::Lfs => self.lfs.open(),
            DesktopCommand::Health => self.health.open(),
            DesktopCommand::PrPreview => self.pr.open(false),
            DesktopCommand::PrDescription => self.pr.open(true),
            DesktopCommand::OpenFolder => self.external.open_folder(),
            DesktopCommand::ChooseTerminal => {
                self.external.choose(crate::external_tools::Tool::Terminal)
            }
            DesktopCommand::ChooseEditor => {
                self.external.choose(crate::external_tools::Tool::Editor)
            }
            DesktopCommand::History => state.navigate(false),
            DesktopCommand::Changes => state.navigate(true),
            DesktopCommand::Navigator => state.layout.toggle_navigator(),
            DesktopCommand::Palette => self.palette.search.open(),
        }
    }

    fn palette(self, state: Workbench, changes: changes::Changes) -> impl IntoElement {
        let palette = self.palette;
        view()
            .child(dynamic(move || {
                palette.search.is_open().then(|| {
                    crate::ui::dialog()
                        .label(|| t!("menu.view.commandPalette"))
                        .close_on_escape(move || palette.preview.active() && !palette.running.get())
                        .on_cancel(move || {
                            if !palette.running.get_untracked() {
                                palette.close();
                            }
                        })
                        .child(crate::ui::command_dialog_body(
                            view().p_3().child(dynamic(move || {
                                if palette.preview.active() {
                                    view().gap_3()
                                        .child(palette.preview.panel())
                                        .child(dynamic(move || palette.error.get().map(text)))
                                        .child(dynamic(move || {
                                            palette.preview.intent().filter(|intent| intent.action != "none").map(|_| {
                                                crate::ui::dialog_primary().child(text(|| t!("palette.run")))
                                                    .disabled(move || palette.running.get() || state.git_busy.get())
                                                    .on_press(move || palette.run(state, self.sync, changes))
                                            })
                                        }))
                                        .into_element()
                                } else {
                                    nsh_base::command()
                                        .accessibility_label(|| Some(t!("menu.view.commandPalette").into()))
                                        .placeholder(|| Some(t!("palette.placeholder").into()))
                                        .search_prefix(crate::chrome::icon(crate::chrome::glyph::SEARCH, 14.0))
                                        .auto_focus(true)
                                        .query(move || Some(palette.search.query().into()))
                                        .on_query_change(move |value: &SharedString| palette.search.change(value))
                                        .search_suffix(dynamic(move || {
                                            (!palette.search.query().trim().is_empty()).then(|| {
                                                crate::ui::dialog_primary().child(text(|| t!("palette.askAi")))
                                                    .disabled(move || !state.active_repository.with(|repo| repo.as_ref().is_some_and(|repo| repo.status == RepoStatus::Active)))
                                                    .on_press(move || palette.ask(state))
                                            })
                                        }))
                                        .items(move || self.palette_items(state))
                                        .loading(move || palette.search.busy())
                                        .footer(dynamic(move || {
                                            if palette.search.busy() {
                                                Some(text(|| t!("palette.searchingCommits")).into_element())
                                            } else {
                                                palette.search.notice().map(|notice| text(notice).into_element())
                                            }
                                        }))
                                        .search_bar_class("flex-row items-center gap-2")
                                        .search_class(theme_class(
                                            "min-w-0 flex-1 rounded-sm border border-input px-2 py-2",
                                            "min-w-0 flex-1 rounded-[6px] border border-input bg-background px-2 py-2 \
                                             focus:outline-2 focus:outline-ring focus:outline-offset-[-1px]",
                                        ))
                                        .list_class(|| {
                                            let height = nsh_core::element::window().height.0 * 0.46;
                                            Some(format!("max-h-[{height}px]").into())
                                        })
                                        .item_class(theme_class(
                                            "cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 focus:bg-accent focus:text-accent-foreground disabled:opacity-50",
                                            "cursor-pointer disabled:cursor-default rounded-[4px] px-2 py-1 focus:bg-primary focus:text-primary-foreground disabled:text-muted-foreground",
                                        ))
                                        .group_class("px-2 py-1 text-muted-foreground")
                                        .empty(text(|| t!("palette.noMatch")))
                                        .on_cancel(move || palette.close())
                                        .on_select(move |id: &SharedString| {
                                            if palette.running.get_untracked() {
                                                return;
                                            }
                                            if id.as_ref() == "commit:continue" {
                                                palette.search.continue_search();
                                                return;
                                            }
                                            if let Some(sha) = id.strip_prefix("commit:") {
                                                palette.close();
                                                state.locate_commit(sha.to_owned());
                                                return;
                                            }
                                            let selected = MENU_GROUPS.iter().flat_map(|(_, entries)| *entries)
                                                .find(|(_, key, _)| *key == id.as_ref());
                                            if let Some(&(command, _, _)) = selected {
                                                palette.close();
                                                self.execute(command, state);
                                            }
                                        })
                                        .into_element()
                                }
                            })),
                            move || {
                                if !palette.running.get_untracked() {
                                    palette.close();
                                }
                            },
                        ))
                })
            }))
            .child(dynamic(move || {
                palette.explanation.active().then(|| {
                    crate::ui::dialog()
                        .label(|| t!("commits.header.explainTitle"))
                        .on_cancel(move || palette.explanation.close())
                        .child(crate::ui::dialog_body(
                            view().p_4().gap_3()
                                .child(crate::ui::dialog_heading(|| t!("commits.header.explainTitle"), move || palette.explanation.close()))
                                .child(palette.explanation.panel()),
                            620.0,
                        ))
                })
            }))
    }

    fn palette_items(self, state: Workbench) -> Vec<nsh_base::CommandItem> {
        let search = self.palette.search;
        let query = SharedString::from(search.query());
        let commands = MENU_GROUPS.iter().flat_map(|(title, entries)| {
            entries
                .iter()
                .filter(|&&(command, _, _)| command != DesktopCommand::Palette)
                .map(|&(command, id, label)| {
                    let label = if command == DesktopCommand::Settings {
                        "palette.command.openSettings"
                    } else {
                        label
                    };
                    nsh_base::CommandItem::new(id, t!(label))
                        .group(menu_title(title))
                        .disabled(!command.enabled(state))
                })
        });
        let commits_title = t!("palette.commitsTitle");
        let commits = search.results().into_iter().map(|commit| {
            let short_sha = commit.sha.get(..7).unwrap_or(&commit.sha);
            nsh_base::CommandItem::new(
                format!("commit:{}", commit.sha),
                format!("{short_sha}  {}", commit.message_summary),
            )
            .group(commits_title.clone())
            .keywords([query.clone()])
        });
        let continuation = search.can_continue().then(|| {
            nsh_base::CommandItem::new("commit:continue", t!("palette.continueSearch"))
                .group(commits_title.clone())
                .keywords([query.clone()])
                .disabled(search.busy())
        });
        commands.chain(commits).chain(continuation).collect()
    }
}

impl Workbench {
    fn new() -> Self {
        let context = signal_with(None, SignalEquals::Never);
        let status = signal(t!("common.loading").into());
        let git_busy = signal(false);
        Self {
            owner: Owner::current(),
            context,
            layout: Layout::new(context, status),
            workspaces: signal(Vec::new()),
            active_workspace: signal(None),
            active_repository: signal(None),
            show_changes: signal(false),
            changes_repositories: stored(HashSet::new()),
            branches: signal(Vec::new()),
            resources: signal(catalog::SidebarResources::default()),
            commits: signal(Vec::new()),
            history_cursor: signal(None),
            selected_commit: signal(None),
            locating_commit: signal(None),
            details: signal(None),
            selected_file: signal(None),
            file_items: signal(Vec::new()),
            file_tree_selection: signal(None),
            expanded_files: signal(Vec::new()),
            diff: signal_with(None, SignalEquals::Never),
            split: signal(false),
            status,
            loading_more: signal(false),
            git_busy,
            updates: Updates::new(git_busy),
            adding_repository: signal(false),
            repository_editor: signal(None),
            repository_confirm_remove: signal(false),
            repository_edit_path: signal(String::new()),
            repository_edit_error: signal(None),
            new_workspace_open: signal(false),
            workspace_delete_requested: signal(false),
            renaming_workspace: signal(None),
            new_workspace_name: signal(String::new()),
            workspace_dialog_error: signal(None),
            creating_workspace: signal(false),
            workspace_request: signal(0),
            repository_request: signal(0),
            selections: stored(HashMap::new()),
            commit_request: signal(0),
            file_request: signal(0),
        }
    }

    fn error(self, error: impl std::fmt::Display) {
        self.status.set(error.to_string().into());
    }

    fn app_error(self, error: &gitwave_core::domain::error::AppError) {
        self.status.set(crate::locale::error_message(error).into());
    }

    fn open_catalog(
        self,
        load: impl FnOnce() -> gitwave_core::domain::error::Result<crate::Catalog> + Send + 'static,
    ) {
        crate::ui::spawn_for(self.owner, async move {
            let catalog = blocking(move || {
                let (context, workspaces, active) = load()?;
                let layout =
                    gitwave_core::application::desktop_preferences::load_layout_ratios(&context);
                Ok::<_, gitwave_core::domain::error::AppError>((
                    context, workspaces, active, layout,
                ))
            })
            .await;
            match catalog {
                Ok(Ok((context, workspaces, active_workspace, layout))) => {
                    match layout {
                        Ok(ratios) => self.layout.restore(ratios),
                        Err(error) => self.app_error(&error),
                    }
                    self.context.set(Some(context));
                    self.workspaces.set(workspaces);
                    if let Some(id) = active_workspace {
                        self.select_workspace(&id);
                    } else {
                        self.status.set(t!("app.sidebar.addToStart").into());
                    }
                }
                Ok(Err(error)) => self.app_error(&error),
                Err(error) => self.error(error),
            }
        });
    }

    fn repositories_added(self, mut workspace: Workspace, last: String, activate: bool) {
        let id = workspace.id.clone();
        self.workspaces.update(|workspaces| {
            if let Some(existing) = workspaces.iter_mut().find(|item| item.id == id) {
                workspace
                    .last_active_repo_id
                    .clone_from(&existing.last_active_repo_id);
                *existing = workspace;
            } else {
                workspaces.push(workspace);
            }
            sort_workspaces(workspaces);
        });
        if activate {
            self.set_active_workspace(Some(&id));
            self.select_repository(&last);
        }
    }

    fn repository_created(self, repository: RepoRef) {
        let workspace_id = repository.workspace_id.clone();
        let id = repository.id.clone();
        self.workspaces.update(|workspaces| {
            if let Some(workspace) = workspaces
                .iter_mut()
                .find(|workspace| workspace.id == workspace_id)
            {
                if let Some(existing) = workspace.repos.iter_mut().find(|repo| repo.id == id) {
                    *existing = repository;
                } else {
                    workspace.repos.push(repository);
                }
            }
        });
        if self
            .active_workspace
            .with_untracked(|active| active.as_deref() == Some(workspace_id.as_str()))
        {
            self.select_repository(&id);
        }
    }

    fn open_repository_editor_for(self, target: RepoRef, confirm_remove: bool) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.repository_edits_busy() || !self.is_current_workspace(&target.workspace_id) {
            return;
        }
        self.git_busy.set(true);
        let workspace = target.workspace_id.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || list_repos(&context, workspace)).await;
            self.git_busy.set(false);
            if !self.is_current_workspace(&target.workspace_id) {
                return;
            }
            match result {
                Ok(Ok(repositories)) => {
                    let current = repositories
                        .iter()
                        .find(|repo| repo.id == target.id)
                        .cloned();
                    self.replace_repositories(&target.workspace_id, repositories);
                    if let Some(current) = current {
                        self.repository_edit_path.set(current.path.clone());
                        self.repository_edit_error.set(None);
                        self.repository_confirm_remove.set(confirm_remove);
                        self.repository_editor.set(Some(current));
                    }
                }
                Ok(Err(error)) => self.app_error(&error),
                Err(error) => self.error(error),
            }
        });
    }

    fn browse_repository_path(self) {
        if self.git_busy.get_untracked() {
            return;
        }
        self.git_busy.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = pick_paths(OpenDialog::folders()).await;
            self.git_busy.set(false);
            match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.first() {
                        self.repository_edit_path
                            .set(path.to_string_lossy().into_owned());
                    }
                }
                Ok(None) => {}
                Err(error) => self
                    .repository_edit_error
                    .set(Some(error.to_string().into())),
            }
        });
    }

    fn edit_repository(self, edit: RepositoryEdit) {
        if let Some(target) = self.repository_editor.get_untracked() {
            self.update_repository(target, edit);
        }
    }

    fn update_repository(self, target: RepoRef, edit: RepositoryEdit) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.repository_edits_busy() || !self.is_current_workspace(&target.workspace_id) {
            return;
        }
        let workspace = target.workspace_id.clone();
        let id = target.id.clone();
        let close = !matches!(edit, RepositoryEdit::Reorder(_));
        let relink = matches!(edit, RepositoryEdit::Relink(_));
        let selection = self.selection_for(Some(workspace.clone()));
        self.git_busy.set(true);
        self.repository_edit_error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let _write = selection
                    .write
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match edit {
                    RepositoryEdit::Relink(path) => {
                        relink_repo(&context, workspace.clone(), id, path)?
                    }
                    RepositoryEdit::Remove => {
                        remove_repo(&context, workspace.clone(), id)?;
                        selection.latest.fetch_add(1, Ordering::AcqRel);
                    }
                    RepositoryEdit::Reorder(order) => {
                        reorder_repos(&context, workspace.clone(), order)?;
                    }
                }
                stored_repositories(&context, &workspace)
            })
            .await;
            self.git_busy.set(false);
            match result {
                Ok(Ok(repositories)) => {
                    if close {
                        self.repository_editor.set(None);
                    }
                    self.replace_repositories(&target.workspace_id, repositories);
                    if relink && self.active_repository.with_untracked(Option::is_none) {
                        self.select_repository(&target.id);
                    }
                }
                Ok(Err(error)) => self.repository_edit_failed(crate::locale::error_message(&error)),
                Err(error) => self.repository_edit_failed(error),
            }
        });
    }

    fn repository_edit_failed(self, error: impl std::fmt::Display) {
        if self.repository_editor.with_untracked(Option::is_some) {
            self.repository_edit_error
                .set(Some(error.to_string().into()));
        } else {
            self.error(error);
        }
    }

    fn repository_edits_busy(self) -> bool {
        self.git_busy.get() || self.adding_repository.get() || self.creating_workspace.get()
    }

    fn is_current_workspace(self, id: &str) -> bool {
        self.active_workspace
            .with_untracked(|active| active.as_deref() == Some(id))
    }

    fn can_move_repository(self, id: &str, step: isize) -> bool {
        self.workspaces.with(|workspaces| {
            workspaces
                .iter()
                .any(|workspace| repository_move_positions(&workspace.repos, id, step).is_some())
        })
    }

    fn move_repository(self, id: &str, step: isize) {
        self.reorder_repository(id, move |repos, _| {
            repository_move_positions(repos, id, step).map(|(_, next)| next)
        });
    }

    fn reorder_repository(
        self,
        id: &str,
        position: impl FnOnce(&[RepoRef], usize) -> Option<usize>,
    ) {
        let edit = self.workspaces.with_untracked(|workspaces| {
            let workspace = workspaces
                .iter()
                .find(|workspace| self.is_current_workspace(&workspace.id))?;
            let index = workspace.repos.iter().position(|repo| repo.id == id)?;
            let next = position(&workspace.repos, index)?;
            if index == next {
                return None;
            }
            let mut order: Vec<_> = workspace.repos.iter().map(|repo| repo.id.clone()).collect();
            let moved = order.remove(index);
            order.insert(next, moved);
            Some((
                workspace.repos[index].clone(),
                RepositoryEdit::Reorder(order),
            ))
        });
        if let Some((target, edit)) = edit {
            self.update_repository(target, edit);
        }
    }

    fn sidebar_repository(self, id: &str) -> Option<(usize, RepoRef)> {
        self.workspaces.with_untracked(|workspaces| {
            workspaces
                .iter()
                .find(|workspace| self.is_current_workspace(&workspace.id))?
                .repos
                .iter()
                .enumerate()
                .find(|(_, repo)| repo.id == id)
                .map(|(index, repo)| (index, repo.clone()))
        })
    }

    fn open_sidebar_repository_editor(self, id: &str, confirm_remove: bool) {
        if let Some((_, repo)) = self.sidebar_repository(id) {
            self.open_repository_editor_for(repo, confirm_remove);
        }
    }

    fn relink_sidebar_repository(self, id: &str) {
        let Some((_, repo)) = self.sidebar_repository(id) else {
            return;
        };
        if repo.status == RepoStatus::Missing {
            self.open_repository_editor_for(repo, false);
        }
    }

    fn replace_repositories(self, workspace_id: &str, repositories: Vec<RepoRef>) {
        let selected = self
            .active_repository
            .get_untracked()
            .filter(|repo| repo.workspace_id == workspace_id);
        let replacement = selected.as_ref().and_then(|selected| {
            repositories
                .iter()
                .find(|repo| repo.id == selected.id)
                .cloned()
        });
        let fallback = repositories
            .iter()
            .find(|repo| repo.status == RepoStatus::Active)
            .cloned();
        self.workspaces.update(|workspaces| {
            if let Some(workspace) = workspaces
                .iter_mut()
                .find(|workspace| workspace.id == workspace_id)
            {
                workspace.last_active_repo_id = workspace
                    .last_active_repo_id
                    .take()
                    .filter(|id| repositories.iter().any(|repo| &repo.id == id));
                workspace.repos = repositories;
            }
        });
        if let Some(selected) = selected {
            match replacement.filter(|repo| repo.status == RepoStatus::Active) {
                Some(repo) if repo != selected => self.load_repository(Some(repo), false),
                None => self.load_repository(fallback, true),
                _ => {}
            }
        }
    }

    fn refresh_presence(self, workspace_id: &str, repositories: &[RepoRef]) {
        let current = self.active_repository.get_untracked();
        let mut updated = None;
        let mut lost_selected = false;
        self.workspaces.update(|workspaces| {
            if let Some(workspace) = workspaces.iter_mut().find(|ws| ws.id == workspace_id) {
                for repo in &mut workspace.repos {
                    if let Some(probed) = repositories
                        .iter()
                        .find(|p| p.id == repo.id && p.path == repo.path)
                        && repo.status != probed.status
                    {
                        if current.as_ref() == Some(repo) {
                            updated = Some(probed.clone());
                        }
                        repo.status = probed.status;
                        repo.missing_since = probed.missing_since;
                    }
                }
                if updated
                    .as_ref()
                    .is_some_and(|repo| repo.status == RepoStatus::Missing)
                {
                    lost_selected = true;
                    updated = workspace
                        .repos
                        .iter()
                        .find(|repo| repo.status == RepoStatus::Active)
                        .cloned();
                }
            }
        });
        if updated.is_some() || lost_selected {
            self.load_repository(updated, true);
        }
    }

    fn open_new_workspace(self) {
        self.workspace_delete_requested.set(false);
        self.renaming_workspace.set(None);
        self.new_workspace_name.set(String::new());
        self.workspace_dialog_error.set(None);
        self.new_workspace_open.set(true);
    }

    fn open_workspace_export(self, transfer: crate::workspace_transfer::Transfer) {
        let active = self.active_workspace.get_untracked();
        self.workspaces.with_untracked(|workspaces| {
            if let Some(workspace) = workspaces
                .iter()
                .find(|workspace| Some(workspace.id.as_str()) == active.as_deref())
            {
                transfer.open_export(workspace);
            }
        });
    }

    fn open_workspace_editor(self, delete: bool) {
        let Some(id) = self.active_workspace.get_untracked() else {
            return;
        };
        let name = self.workspaces.with_untracked(|workspaces| {
            workspaces
                .iter()
                .find(|workspace| workspace.id == id.as_ref())
                .map(|workspace| workspace.name.clone())
        });
        if let Some(name) = name {
            self.workspace_delete_requested.set(delete);
            self.renaming_workspace.set(Some(id.to_string()));
            self.new_workspace_name.set(name);
            self.workspace_dialog_error.set(None);
            self.new_workspace_open.set(true);
        }
    }

    fn save_workspace_name(self) {
        if self.creating_workspace.get_untracked() {
            return;
        }
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        let name = self.new_workspace_name.get_untracked();
        if name.trim().is_empty() {
            return;
        }
        self.creating_workspace.set(true);
        self.workspace_dialog_error.set(None);
        let renaming = self.renaming_workspace.get_untracked();
        crate::ui::spawn_for(self.owner, async move {
            if let Some(id) = renaming {
                let result = blocking(move || rename_workspace(&context, id, name)).await;
                self.creating_workspace.set(false);
                match result {
                    Ok(Ok(renamed)) => {
                        self.workspaces.update(|workspaces| {
                            if let Some(workspace) =
                                workspaces.iter_mut().find(|item| item.id == renamed.id)
                            {
                                workspace.name = renamed.name;
                                workspace.updated_at = renamed.updated_at;
                            }
                            sort_workspaces(workspaces);
                        });
                        self.new_workspace_open.set(false);
                    }
                    Ok(Err(error)) => self
                        .workspace_dialog_error
                        .set(Some(crate::locale::error_message(&error).into())),
                    Err(error) => self
                        .workspace_dialog_error
                        .set(Some(error.to_string().into())),
                }
                return;
            }
            let result = blocking(move || create_workspace(&context, name)).await;
            self.creating_workspace.set(false);
            match result {
                Ok(Ok(workspace)) => {
                    let id = workspace.id.clone();
                    self.workspaces.update(|workspaces| {
                        workspaces.push(workspace);
                        sort_workspaces(workspaces);
                    });
                    self.new_workspace_open.set(false);
                    self.select_workspace(&id);
                }
                Ok(Err(error)) => self
                    .workspace_dialog_error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self
                    .workspace_dialog_error
                    .set(Some(error.to_string().into())),
            }
        });
    }

    fn delete_workspace(self) {
        if self.creating_workspace.get_untracked()
            || self.adding_repository.get_untracked()
            || self.git_busy.get_untracked()
        {
            return;
        }
        let Some((context, id)) = self
            .context
            .get_untracked()
            .zip(self.renaming_workspace.get_untracked())
        else {
            return;
        };
        self.creating_workspace.set(true);
        self.workspace_dialog_error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let target = id.clone();
            let result = blocking(move || delete_workspace(&context, target)).await;
            self.creating_workspace.set(false);
            match result {
                Ok(Ok(())) => {
                    self.workspaces
                        .update(|items| items.retain(|workspace| workspace.id != id));
                    self.new_workspace_open.set(false);
                    if self
                        .active_workspace
                        .with_untracked(|active| active.as_deref() == Some(id.as_str()))
                    {
                        self.set_active_workspace(None);
                        self.load_repository(None, false);
                    }
                }
                Ok(Err(error)) => self
                    .workspace_dialog_error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self
                    .workspace_dialog_error
                    .set(Some(error.to_string().into())),
            }
        });
    }

    fn select_workspace(self, id: &str) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if !self
            .workspaces
            .with_untracked(|items| items.iter().any(|workspace| workspace.id == id))
            || (self.is_current_workspace(id)
                && self.active_repository.with_untracked(Option::is_some))
        {
            return;
        }
        self.set_active_workspace(Some(id));
        self.load_repository(None, false);
        let request = next_request(self.workspace_request);
        let id = id.to_owned();
        crate::ui::spawn_for(self.owner, async move {
            let target = id.clone();
            let result = blocking(move || list_repos(&context, target)).await;
            if request != self.workspace_request.get_untracked() || !self.is_current_workspace(&id)
            {
                return;
            }
            match result {
                Ok(Ok(repositories)) => {
                    self.replace_repositories(&id, repositories);
                    if self.active_repository.with_untracked(Option::is_none) {
                        let repository = self.workspaces.with_untracked(|workspaces| {
                            let workspace =
                                workspaces.iter().find(|workspace| workspace.id == id)?;
                            initial_repository(workspace).cloned()
                        });
                        self.load_repository(repository, false);
                    }
                }
                Ok(Err(error)) => self.app_error(&error),
                Err(error) => self.error(error),
            }
        });
    }

    fn set_active_workspace(self, id: Option<&str>) {
        if self
            .active_workspace
            .with_untracked(|active| active.as_deref() == id)
        {
            return;
        }
        next_request(self.workspace_request);
        self.active_workspace.set(id.map(|id| id.to_owned().into()));
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        let selection = self.selection_for(None);
        let request = selection
            .latest
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let id = id.map(str::to_owned);
        crate::ui::spawn_for(self.owner, async move {
            let pending = selection.clone();
            let result = blocking(move || {
                let _write = pending
                    .write
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if pending.latest.load(Ordering::Acquire) == request {
                    catalog::save_active_workspace(&context, id.as_deref())?;
                }
                Ok::<_, gitwave_core::domain::error::AppError>(())
            })
            .await;
            if selection.latest.load(Ordering::Acquire) == request {
                match result {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => self.app_error(&error),
                    Err(error) => self.error(error),
                }
            }
        });
    }

    fn select_repository(self, id: &str) {
        if self
            .active_repository
            .with_untracked(|repo| repo.as_ref().is_some_and(|repository| repository.id == id))
        {
            return;
        }
        let repository = self.workspaces.with_untracked(|workspaces| {
            workspaces
                .iter()
                .filter(|workspace| self.is_current_workspace(&workspace.id))
                .flat_map(|workspace| &workspace.repos)
                .find(|repo| repo.id == id && repo.status == RepoStatus::Active)
                .cloned()
        });
        if repository.is_some() {
            self.load_repository(repository, true);
        }
    }

    fn load_repository(self, repository: Option<RepoRef>, persist_selection: bool) {
        let request = next_request(self.repository_request);
        let selection = if persist_selection && let Some(repo) = &repository {
            let selection = self.selection_for(Some(repo.workspace_id.clone()));
            selection.latest.store(request, Ordering::Release);
            self.workspaces.update(|workspaces| {
                if let Some(workspace) = workspaces
                    .iter_mut()
                    .find(|item| item.id == repo.workspace_id)
                {
                    workspace.last_active_repo_id = Some(repo.id.clone());
                }
            });
            Some(selection)
        } else {
            None
        };
        batch(|| {
            let changes = repository.as_ref().is_some_and(|repo| {
                self.changes_repositories
                    .with(|selected| selected.contains(&repo.id))
            });
            self.show_changes.set(changes);
            self.active_repository.set(repository.clone());
            self.layout.focused.set(false);
        });
        self.branches.set(Vec::new());
        self.resources.set(Default::default());
        self.commits.set(Vec::new());
        self.history_cursor.set(None);
        self.loading_more.set(false);
        next_request(self.commit_request);
        self.selected_commit.set(None);
        self.locating_commit.set(None);
        self.details.set(None);
        self.clear_file();

        let Some(repository) = repository else {
            self.status.set(t!("app.emptyState.noRepoTitle").into());
            return;
        };
        let loading: SharedString = t!("app.sidebar.loadingRepository").into();
        self.status.set(loading.clone());
        let context = self.context.get_untracked();
        let resource_path = PathBuf::from(&repository.path);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                if let (Some(selection), Some(context)) = (selection, context) {
                    let _write = selection
                        .write
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if selection.latest.load(Ordering::Acquire) == request {
                        set_active_repo(&context, repository.workspace_id, Some(repository.id))?;
                    }
                }
                catalog::load_repository(Path::new(&repository.path))
            })
            .await;
            if request != self.repository_request.get_untracked() {
                return;
            }
            match result {
                Ok(Ok((page, branches))) => {
                    self.branches.set(branches);
                    self.commits.set(page.commits);
                    self.history_cursor.set(page.next_cursor);
                    self.load_resources(resource_path, request);
                    if self.status.with_untracked(|status| status == &loading) {
                        self.status.set(SharedString::default());
                    }
                }
                Ok(Err(error)) => self.app_error(&error),
                Err(error) => self.error(error),
            }
        });
    }

    fn refresh_history(self) {
        let Some(path) = self.repository_path() else {
            return;
        };
        let request = next_request(self.repository_request);
        self.loading_more.set(false);
        let resource_path = path.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || catalog::load_repository(&path)).await;
            if request != self.repository_request.get_untracked() {
                return;
            }
            match result {
                Ok(Ok((page, branches))) => {
                    self.branches.set(branches);
                    self.commits.set(page.commits);
                    self.history_cursor.set(page.next_cursor);
                    self.load_resources(resource_path, request);
                }
                Ok(Err(error)) => self.app_error(&error),
                Err(error) => self.error(error),
            }
        });
    }

    fn refresh_view(self, changes: changes::Changes) {
        self.refresh_history();
        changes.refresh(self.active_repository.get_untracked(), true);
    }

    fn load_resources(self, path: PathBuf, request: u64) {
        crate::ui::spawn_for(self.owner, async move {
            if let Ok(Ok(resources)) = blocking(move || catalog::load_resources(&path)).await
                && self.repository_request.get_untracked() == request
            {
                self.resources.set(resources);
            }
        });
    }

    fn refresh_workbench(self, sync: Sync, changes: changes::Changes) {
        let Some((context, workspace)) = self
            .context
            .get_untracked()
            .zip(self.active_workspace.get_untracked())
        else {
            return;
        };
        if self.repository_edits_busy() {
            return;
        }
        self.git_busy.set(true);
        self.status.set(t!("status.sync.refreshing").into());
        crate::ui::spawn_for(self.owner, async move {
            let target = workspace.to_string();
            let result = blocking(move || list_repos(&context, target)).await;
            self.git_busy.set(false);
            if !self.is_current_workspace(&workspace) {
                return;
            }
            let repositories = match result {
                Ok(Ok(repositories)) => repositories,
                Ok(Err(error)) => {
                    self.app_error(&error);
                    return;
                }
                Err(error) => {
                    self.error(error);
                    return;
                }
            };
            self.refresh_presence(&workspace, &repositories);
            let update = move || {
                self.refresh_history();
                changes.refresh(self.active_repository.get_untracked(), true);
            };
            update();
            let started_fetch = self.active_repository.with_untracked(|repo| {
                repo.as_ref()
                    .is_some_and(|repo| repo.status == RepoStatus::Active)
            }) && sync.refresh_selected(update);
            if !started_fetch
                && self
                    .status
                    .with_untracked(|s| s.as_str() == t!("status.sync.refreshing"))
            {
                self.status.set(t!("status.sync.refreshed").into());
            }
        });
    }

    fn load_more(self) {
        if self.loading_more.get_untracked() {
            return;
        }
        let Some((path, cursor)) = self
            .repository_path()
            .zip(self.history_cursor.get_untracked())
        else {
            return;
        };
        let request = self.repository_request.get_untracked();
        self.loading_more.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || catalog::load_more(&path, &cursor)).await;
            if request != self.repository_request.get_untracked() {
                return;
            }
            self.loading_more.set(false);
            match result {
                Ok(Ok(page)) => {
                    self.commits.update(|commits| commits.extend(page.commits));
                    self.history_cursor.set(page.next_cursor);
                }
                Ok(Err(error)) if error.code() == HISTORY_CURSOR_EXPIRED => {
                    self.load_repository(self.active_repository.get_untracked(), false);
                }
                Ok(Err(error)) => {
                    self.locating_commit.set(None);
                    self.app_error(&error);
                }
                Err(error) => {
                    self.locating_commit.set(None);
                    self.error(error);
                }
            }
        });
    }

    fn locate_commit(self, sha: String) {
        self.navigate(false);
        self.select_commit(sha.clone());
        self.locating_commit.set(Some(sha));
    }

    fn navigate(self, changes: bool) {
        let Some(id) = self.active_repository.with_untracked(|repo| {
            repo.as_ref()
                .filter(|repo| repo.status == RepoStatus::Active)
                .map(|repo| repo.id.clone())
        }) else {
            return;
        };
        self.changes_repositories.with(|repositories| {
            if changes {
                repositories.insert(id);
            } else {
                repositories.remove(&id);
            }
        });
        self.show_changes.set(changes);
        self.layout.focused.set(false);
    }

    fn select_commit(self, sha: String) {
        self.locating_commit.set(None);
        let Some(path) = self.repository_path() else {
            return;
        };
        if self
            .selected_commit
            .with_untracked(|selected| selected.as_ref() == Some(&sha))
        {
            return;
        }
        let request = next_request(self.commit_request);
        self.selected_commit.set(Some(sha.clone()));
        self.details.set(None);
        self.clear_file();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                let details = catalog::load_commit(&path, &sha)?;
                let items = history_view::files_tree(&details.files);
                let first_file = history_view::first_file(&items);
                Ok::<_, gitwave_core::domain::error::AppError>((details, items, first_file))
            })
            .await;
            if request != self.commit_request.get_untracked() {
                return;
            }
            match result {
                Ok(Ok((details, items, first_file))) => {
                    self.file_items.set(items);
                    self.details.set(Some(details));
                    if let Some(file) = first_file {
                        self.expanded_files.set(
                            file.match_indices('/')
                                .map(|(index, _)| SharedString::from(file[..=index].to_owned()))
                                .collect(),
                        );
                        self.select_file(&file);
                    }
                }
                Ok(Err(error)) => {
                    self.selected_commit.set(None);
                    self.app_error(&error);
                }
                Err(error) => {
                    self.selected_commit.set(None);
                    self.error(error);
                }
            }
        });
    }

    fn clear_file(self) {
        next_request(self.file_request);
        self.selected_file.set(None);
        self.file_items.set(Vec::new());
        self.file_tree_selection.set(None);
        self.expanded_files.set(Vec::new());
        self.diff.set(None);
    }

    fn select_file(self, file: &SharedString) {
        self.file_tree_selection.set(Some(file.clone()));
        let Some(summary) = self.details.with_untracked(|details| {
            details
                .as_ref()
                .and_then(|commit| commit.files.iter().find(|item| item.path == file.as_ref()))
                .cloned()
        }) else {
            return;
        };
        let Some((path, sha)) = self
            .repository_path()
            .zip(self.selected_commit.get_untracked())
        else {
            return;
        };
        if self
            .selected_file
            .with_untracked(|selected| selected.as_ref() == Some(file))
        {
            return;
        }
        let request = next_request(self.file_request);
        self.selected_file.set(Some(file.clone()));
        self.diff.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || catalog::load_diff(&path, &sha, &summary)).await;
            if request != self.file_request.get_untracked() {
                return;
            }
            match result {
                Ok(Ok(preview)) => self.diff.set(Some(preview)),
                Ok(Err(error)) => self.app_error(&error),
                Err(error) => self.error(error),
            }
        });
    }

    fn selection_for(self, workspace_id: Option<String>) -> Arc<Selection> {
        self.selections
            .with(|items| Arc::clone(items.entry(workspace_id).or_default()))
    }

    fn repository_path(self) -> Option<PathBuf> {
        self.active_repository
            .with_untracked(|repository| repository.as_ref().map(|repo| PathBuf::from(&repo.path)))
    }
}

fn sort_workspaces(workspaces: &mut [Workspace]) {
    workspaces.sort_by_key(|workspace| std::cmp::Reverse(workspace.updated_at));
}

fn initial_repository(workspace: &Workspace) -> Option<&RepoRef> {
    let mut available = workspace
        .repos
        .iter()
        .filter(|repo| repo.status == RepoStatus::Active);
    available
        .clone()
        .find(|repo| Some(repo.id.as_str()) == workspace.last_active_repo_id.as_deref())
        .or_else(|| available.next())
}

fn next_request(epoch: Signal<u64>) -> u64 {
    let request = epoch.get_untracked().wrapping_add(1);
    epoch.set(request);
    request
}

pub(crate) fn workbench(
    close_request: Signal<u64>,
    open_catalog: impl FnOnce() -> gitwave_core::domain::error::Result<crate::Catalog> + Send + 'static,
    data_directory: Option<PathBuf>,
    protected_export_paths: fn() -> Vec<PathBuf>,
) -> impl IntoElement {
    let confirmations = crate::confirmation::Confirmations::new();
    let appearance = use_context::<crate::appearance::Preferences>()
        .expect("the workbench inherits appearance preferences");
    let state = Workbench::new();
    let show_changes = state.show_changes;
    let palette = CommandPalette::new(state);
    let commit_actions = crate::commit_actions::CommitActions::new(
        state.context,
        state.active_repository,
        state.details,
        show_changes,
        state.git_busy,
        state.status,
    );
    let settings = crate::settings::Settings::new(
        state.context,
        state.active_repository,
        state.status,
        state.active_workspace,
        appearance,
        state.updates,
    );
    effect(move || {
        let shortcuts = settings.shortcuts.get();
        if !shortcuts
            .iter()
            .any(|shortcut| crate::settings::is_legacy_settings_shortcut(shortcut))
        {
            on_key(crate::settings::LEGACY_SETTINGS_SHORTCUT, move |_| {
                settings.open()
            });
        }
        let [history, changes, preferences, command_palette] = shortcuts;
        on_key(&history, move |_| state.navigate(false));
        on_key(&changes, move |_| state.navigate(true));
        on_key(&preferences, move |_| settings.open());
        on_key(&command_palette, move |_| {
            if palette.search.is_open() {
                if !palette.running.get_untracked() {
                    palette.close();
                }
            } else {
                palette.search.open();
            }
        });
    });
    let changes = changes::Changes::new(
        state.context,
        state.active_repository,
        state.status,
        show_changes,
        state.git_busy,
        confirmations,
    );
    effect(move || changes.refresh(state.active_repository.get(), true));
    effect(move || {
        if show_changes.get() {
            changes.refresh(state.active_repository.get_untracked(), false);
        } else {
            changes.hide();
        }
    });
    let auto_refresh = crate::auto_refresh::Refresh::new(
        state.context,
        state.active_workspace,
        state.git_busy,
        state.status,
    );
    auto_refresh.watch(settings.refresh, move |workspace, repositories| {
        state.refresh_presence(workspace, &repositories);
        if state.is_current_workspace(workspace) {
            state.refresh_history();
            changes.refresh(state.active_repository.get_untracked(), false);
        }
    });
    let status_poll = stored(None::<Spawned<()>>);
    effect(move || {
        if let Some(previous) = status_poll.replace(None) {
            previous.cancel();
        }
        let repo = state.active_repository.get();
        let _visible = show_changes.get();
        if repo
            .as_ref()
            .is_none_or(|repo| repo.status != RepoStatus::Active)
        {
            return;
        }
        let next = state.owner.run(|| {
            spawn(async move {
                loop {
                    timer(changes.poll_interval()).await;
                    changes.refresh(state.active_repository.get_untracked(), false);
                }
            })
        });
        status_poll.replace(Some(next));
    });
    state.open_catalog(open_catalog);
    let working_copy = signal(None);
    effect(move || working_copy.set(changes.working_copy()));
    let sync = crate::sync::Sync::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
        confirmations,
        working_copy,
    );

    let stashes = crate::stashes::Stashes::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
    );
    let tags = crate::tags::Tags::new(
        state.context,
        state.active_repository,
        state.selected_commit,
        state.git_busy,
        state.status,
    );
    let worktrees = crate::worktrees::Worktrees::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
    );
    let submodules = crate::submodules::Submodules::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
    );
    let repository_add = crate::repository_add::AddRepositories::new(
        state.context,
        state.active_workspace,
        state.repository_request,
        state.adding_repository,
        state.status,
    );
    let repository_setup = crate::repository_setup::RepositorySetup::new(
        state.context,
        state.active_workspace,
        state.status,
        state.git_busy,
        state.adding_repository,
    );
    let interactive_rebase = crate::interactive_rebase::InteractiveRebase::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
        computed(move || changes.verified_change_count()),
    );
    let menus = DesktopMenus {
        settings,
        transfer: crate::workspace_transfer::Transfer::new(
            state.context,
            state.creating_workspace,
            state.status,
            protected_export_paths,
        ),
        hooks: crate::hooks::Hooks::new(state.active_repository, state.git_busy, state.status),
        lfs: crate::lfs::Lfs::new(state.active_repository, state.git_busy),
        add: repository_add,
        setup: repository_setup,
        palette,
        about: signal(false),
        sync,
        stashes,
        tags,
        worktrees,
        submodules,
        branch_actions: branches::Branches::new(
            branches::BranchInputs {
                context: state.context,
                entries: state.branches,
                repo: state.active_repository,
                selected_commit: state.selected_commit,
                notice: state.status,
                busy: state.git_busy,
            },
            confirmations,
        ),
        changes,
        external: crate::external_tools::ExternalTools::new(
            state.context,
            state.active_repository,
            state.status,
        ),
        health: crate::health::Health::new(state.context, state.active_repository),
        pr: crate::pr_description::PrDescription::new(state.context, state.active_repository),
    };
    menus.register(state);
    on_key(crate::settings::REFRESH_SHORTCUT, move |_| {
        menus.execute(DesktopCommand::Refresh, state)
    });
    let refresh = move || state.refresh_view(changes);
    let uses_glass = crate::appearance::uses_glass();
    let uses_liquid = crate::appearance::uses_liquid();
    let uses_native_glass = crate::appearance::uses_native_glass();
    let fitting_width =
        move || nsh_core::element::window().width.0 - (appearance.ui_size().0 - 12.0) * 18.0;
    let compact_controls = move || fitting_width() < 1136.0;
    let compact_title = move || fitting_width() < 1296.0;

    let title_left = move || {
        let area = nsh_core::element::desktop::title_bar();
        let margin = if cfg!(target_os = "macos") {
            70.0
        } else if compact_title() {
            12.0
        } else {
            20.0
        };
        px(area.left.0.max(margin))
    };
    let title_right = move || nsh_core::element::desktop::title_bar().right;
    let title_width = signal(px(0.0));
    let left_controls_width = signal(px(0.0));
    let right_controls_width = signal(px(0.0));
    let status_inset = move || {
        let left = title_left().0 + left_controls_width.get().0;
        let right = title_right().0 + right_controls_width.get().0;
        px((left.max(right) + 4.0).min(title_width.get().0 * 0.5))
    };
    let status_label = move || {
        let status = state.status.get();
        if status.trim().is_empty() {
            t!("app.workbench.ready").into()
        } else {
            status
        }
    };

    view()
        .relative()
        .flex_1()
        .text_size(move || appearance.ui_size())
        .bg(move || {
            if uses_native_glass() {
                AdaptiveColor::new(transparent_black(), transparent_black())
            } else if uses_glass() {
                theme()
                    .color("workbench-glass-canvas")
                    .unwrap_or(theme().background)
            } else {
                theme().background
            }
        })
        .text_color(move || theme().foreground)
        .child(when(uses_liquid, crate::ui::liquid_orbs))
        .child(
            view()
                .h(px(crate::layout::TITLE_BAR_HEIGHT))
                .relative()
                .flex_none()
                .window_drag(true)
                .flex_row()
                .items_center()
                .gap_2()
                .macos_backdrop(move || {
                    uses_native_glass().then(|| {
                        let mut backdrop = nsh_core::MacOsBackdrop::default();
                        backdrop.material = nsh_core::MacOsBackdropMaterial::Titlebar;
                        backdrop.blending = nsh_core::MacOsBackdropBlending::BehindWindow;
                        backdrop.state = nsh_core::MacOsBackdropState::FollowsWindowActiveState;
                        backdrop
                    })
                })
                .app_class(crate::ui::glass_class(
                    "border-b border-workbench-divider bg-workbench-title",
                    "border-b border-workbench-glass-border bg-linear-to-br from-workbench-glass-title via-workbench-frost-mid to-workbench-frost-edge",
                ))
                .child(when(uses_glass, || [
                    crate::ui::frost_layer("bg-radial from-workbench-frost-light to-transparent to-72%")
                        .left(px(0.0)).top(px(0.0)).w(relative(0.75)).h_full(),
                    crate::ui::frost_layer("bg-radial from-workbench-frost-shade to-transparent to-72%")
                        .right(px(0.0)).top(px(0.0)).w(relative(0.58)).h_full(),
                    crate::ui::frost_layer("bg-linear-to-r from-workbench-frost-rim via-workbench-frost-rim to-transparent")
                        .left(px(0.0)).right(px(0.0)).top(px(0.0)).h(px(1.0)),
                ]))
                .pl(title_left)
                .pr(title_right)
                .on_layout(move |bounds: &Bounds<Points>| title_width.set(bounds.size.width))
                .child(
                    view().flex_row().items_center().gap_2().flex_none()
                        .on_layout(move |bounds: &Bounds<Points>| left_controls_width.set(bounds.size.width))
                        .child(
                            view().flex_row().items_center().gap_2().flex_none()
                                .child(crate::chrome::icon(crate::chrome::glyph::BRANCH, 23.0)
                                    .app_class("text-workbench-ink"))
                                .child(text("GitWave").app_class("text-[18px] font-bold")),
                        )
                        .child(
                            (!cfg!(target_os = "macos")).then(|| menus.title_menus(state, close_request, compact_title)),
                        )
                        .child(menus.external.controls()),
                )
                .child(view().flex_1().h_full().min_w(px(0.0)))
                .child(
                    view().flex_row().gap_2().px_2().items_center().flex_none()
                        .on_layout(move |bounds: &Bounds<Points>| right_controls_width.set(bounds.size.width))
                        .child(stashes.toolbar_button(move || changes.can_stash(), compact_controls))
                        .child(sync.controls(refresh, compact_controls)),
                )
                .child(
                    view().absolute().top(px(0.0)).bottom(px(0.0))
                        .left(status_inset).right(status_inset)
                        .pointer_events(nsh_core::PointerEvents::BoxNone)
                        .items_center().justify_center()
                        .child(text(status_label)
                            .app_class("text-[11px] text-workbench-muted")
                            .max_w(relative(1.0))
                            .truncate()
                            .tooltip(crate::chrome::tooltip_label(status_label))),
                ),
        )
        .child(state.layout.panes(
            Divider::Navigator,
            sidebar(state, show_changes, changes, menus, interactive_rebase),
            view().flex_1().min_w(px(0.0)).min_h(px(0.0))
                .app_class(crate::ui::glass_class("bg-background", "bg-workbench-glass-stage"))
                .child(dynamic(move || {
                    if !show_changes.get() {
                        return None;
                    }
                    state.active_repository.get().map(|repository| {
                        repository_context(
                            repository,
                            menus.branch_actions,
                            refresh,
                            workbench_activity(state, sync, auto_refresh),
                        )
                    })
                }))
                .child(when(move || show_changes.get() && state.active_repository.with(Option::is_none), move || {
                    workbench_activity(state, sync, auto_refresh).justify_end().px_3()
                }))
                .child(dynamic(move || {
                    if show_changes.get() {
                        changes::panel(changes, state.layout, move || {
                            state.refresh_history()
                        })
                        .into_element()
                    } else {
                        history(
                            state,
                            commit_actions,
                            menus.branch_actions,
                            menus.tags,
                            sync,
                            changes,
                            interactive_rebase,
                            workbench_activity(state, sync, auto_refresh),
                            refresh,
                            move |tip| {
                                state.refresh_history();
                                if let Some(tip) = tip {
                                    state.select_commit(tip);
                                }
                                changes.refresh(state.active_repository.get_untracked(), true);
                            },
                        )
                        .into_element()
                    }
                })),
        ))
        .child(menus.palette(state, changes))
        .child(menus.health.dialog())
        .child(menus.pr.dialog())
        .child(repository_add.dialog(move |workspace, last, activate| {
            state.repositories_added(workspace, last, activate);
        }))
        .child(repository_setup.dialog(move |repo| state.repository_created(repo)))
        .child(settings.dialog())
        .child(stashes.dialog(refresh))
        .child(tags.dialog(refresh))
        .child(worktrees.dialog(refresh))
        .child(submodules.dialog(refresh))
        .child(menus.hooks.dialogs())
        .child(
            menus
                .lfs
                .dialogs(move || changes.refresh(state.active_repository.get_untracked(), true)),
        )
        .child(menus.branch_actions.dialog(refresh))
        .child(interactive_rebase.dialog(refresh))
        .child(crate::about::dialog_content(menus.about, state.status, data_directory))
        .child(crate::quit_guard::guard(
            close_request,
            state.context,
            state.workspaces,
            state.active_workspace,
            state.git_busy,
            state.updates,
            state.status,
        ))
        .child(dynamic(move || {
            state.new_workspace_open.get().then(|| {
                if state.workspace_delete_requested.get_untracked() {
                    remove_workspace_dialog(state).into_element()
                } else {
                    workspace_name_dialog(state).into_element()
                }
            })
        }))
        .child(confirmations.panel())
        .child(state.updates.dialog())
}

fn workspace_name_dialog(state: Workbench) -> impl IntoElement {
    use crate::ui;

    let original_name = state
        .renaming_workspace
        .with_untracked(Option::is_some)
        .then(|| state.new_workspace_name.get_untracked());
    let renaming = original_name.is_some();
    let title = move || {
        if let Some(name) = &original_name {
            t!("commits.workspace.renameTitle", name = name)
        } else {
            t!("commits.workspace.createTitle")
        }
    };
    let close = move || {
        if !state.creating_workspace.get_untracked() {
            state.new_workspace_open.set(false);
        }
    };
    ui::dialog()
        .label(title.clone())
        .on_cancel(close)
        .child(ui::dialog_body_with_backdrop(
            view()
                .p_4()
                .gap_3()
                .child(ui::dialog_heading_with_close(
                    title,
                    close,
                    state.creating_workspace,
                ))
                .child(
                    ui::focused_dialog_input(close)
                        .label(|| t!("commits.workspace.namePlaceholder"))
                        .placeholder(move || {
                            if renaming {
                                String::new()
                            } else {
                                t!("commits.workspace.namePlaceholder")
                            }
                        })
                        .value(state.new_workspace_name)
                        .readonly(state.creating_workspace)
                        .on_change(move |name: &str| {
                            state.new_workspace_name.set(name.to_owned());
                            state.workspace_dialog_error.set(None);
                        })
                        .on_submit(move |_: &str| state.save_workspace_name()),
                )
                .child(dynamic(move || {
                    state.workspace_dialog_error.get().map(ui::dialog_error)
                }))
                .child(ui::dialog_form_actions(
                    ui::dialog_cancel()
                        .w(px(110.0))
                        .disabled(state.creating_workspace)
                        .on_press(close),
                    ui::dialog_primary()
                        .child(text(move || {
                            if renaming {
                                t!("common.save")
                            } else {
                                t!("workspace.create.submit")
                            }
                        }))
                        .disabled(move || {
                            state.creating_workspace.get()
                                || state.new_workspace_name.with(|name| name.trim().is_empty())
                        })
                        .on_press(move || state.save_workspace_name()),
                )),
            480.0,
            false,
            close,
        ))
}

fn remove_workspace_dialog(state: Workbench) -> impl IntoElement {
    use crate::ui;

    let name = state.new_workspace_name.get_untracked();
    let title = move || t!("workspace.delete.title", name = &name);
    let close = move || {
        if !state.creating_workspace.get_untracked() {
            state.new_workspace_open.set(false);
        }
    };
    ui::dialog()
        .label(title.clone())
        .role(AccessibilityRole::AlertDialog)
        .on_cancel(close)
        .child(ui::dialog_body_in_viewport(
            view()
                .p_4()
                .gap_3()
                .child(ui::dialog_heading_with_close(
                    title,
                    close,
                    state.creating_workspace,
                ))
                .child(ui::dialog_description(|| {
                    t!("workspace.delete.description")
                }))
                .child(dynamic(move || {
                    state.workspace_dialog_error.get().map(ui::dialog_error)
                }))
                .child(ui::dialog_form_actions(
                    ui::dialog_cancel()
                        .w(px(110.0))
                        .disabled(state.creating_workspace)
                        .on_press(close),
                    ui::dialog_danger()
                        .child(text(|| t!("common.delete")))
                        .disabled(move || {
                            state.creating_workspace.get()
                                || state.adding_repository.get()
                                || state.git_busy.get()
                        })
                        .on_press(move || state.delete_workspace()),
                )),
            480.0,
            0.9,
            true,
        ))
}

fn repository_editor(state: Workbench, repository: RepoRef) -> impl IntoElement {
    use crate::ui;

    let confirming = state.repository_confirm_remove;
    let opened_for_removal = confirming.get_untracked();
    let close = move || {
        if !state.git_busy.get_untracked() {
            state.repository_editor.set(None);
        }
    };
    dynamic(move || {
        if confirming.get() {
            let cancel = move || {
                if !state.git_busy.get_untracked() {
                    if opened_for_removal {
                        close();
                    } else {
                        confirming.set(false);
                    }
                }
            };
            remove_repository_dialog(state, repository.path.clone(), cancel).into_element()
        } else if repository.status == RepoStatus::Missing {
            relink_repository_dialog(state, repository.path.clone(), close).into_element()
        } else {
            let title = || t!("app.sidebar.editRepository");
            ui::dialog()
                .label(title)
                .on_cancel(close)
                .child(ui::dialog_body(
                    view()
                        .p_4()
                        .gap_3()
                        .child(ui::dialog_heading(title, close))
                        .child(text(repository.path.clone()))
                        .child(dynamic(move || {
                            state.repository_edit_error.get().map(ui::dialog_error)
                        }))
                        .child(
                            ui::dialog_actions()
                                .child(
                                    ui::dialog_danger()
                                        .child(text(|| t!("app.sidebar.removeFromWorkspace")))
                                        .disabled(state.git_busy)
                                        .on_press(move || confirming.set(true)),
                                )
                                .child(ui::dialog_close().disabled(state.git_busy).on_press(close)),
                        ),
                    520.0,
                ))
                .into_element()
        }
    })
}

fn relink_repository_dialog(
    state: Workbench,
    path: String,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    use crate::{chrome, ui};

    let title = move || t!("workspace.relink.title", path = &path);
    let path_label = || t!("workspace.relink.pathPlaceholder");
    let relink = move || {
        let path = state.repository_edit_path.get_untracked();
        let path = path.trim();
        if !path.is_empty() {
            state.edit_repository(RepositoryEdit::Relink(path.to_owned()));
        }
    };
    ui::dialog()
        .label(title.clone())
        .on_cancel(close)
        .child(ui::dialog_body_with_backdrop(
            view()
                .p_4()
                .gap_3()
                .child(ui::dialog_heading_with_close(title, close, state.git_busy))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            ui::focused_dialog_input(close)
                                .label(path_label)
                                .placeholder(path_label)
                                .flex_1()
                                .min_w(px(0.0))
                                .value(state.repository_edit_path)
                                .readonly(state.git_busy)
                                .on_change(move |value: &str| {
                                    state.repository_edit_path.set(value.to_owned());
                                    state.repository_edit_error.set(None);
                                })
                                .on_submit(move |_: &str| relink()),
                        )
                        .child(
                            ui::dialog_secondary()
                                .w(px(30.0))
                                .h(px(30.0))
                                .px_0()
                                .accessibility_label(|| Some(t!("common.browse").into()))
                                .child(chrome::icon(chrome::glyph::OPEN_FOLDER, 14.0))
                                .disabled(state.git_busy)
                                .on_press(move || state.browse_repository_path()),
                        ),
                )
                .child(dynamic(move || {
                    state.repository_edit_error.get().map(ui::dialog_error)
                }))
                .child(ui::dialog_form_actions(
                    ui::dialog_cancel()
                        .w(relative(0.3125))
                        .disabled(state.git_busy)
                        .on_press(close),
                    ui::dialog_primary()
                        .child(text(|| t!("workspace.relink.submit")))
                        .disabled(move || {
                            state.git_busy.get()
                                || state
                                    .repository_edit_path
                                    .with(|path| path.trim().is_empty())
                        })
                        .on_press(relink),
                )),
            480.0,
            false,
            close,
        ))
}

fn remove_repository_dialog(
    state: Workbench,
    path: String,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    use crate::ui;

    let name = Path::new(&path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&path)
        .to_owned();
    let title = move || t!("workspace.remove.title", name = &name);
    ui::dialog()
        .role(AccessibilityRole::AlertDialog)
        .label(title.clone())
        .on_cancel(close)
        .child(ui::dialog_body_in_viewport(
            view()
                .p_4()
                .gap_3()
                .child(ui::dialog_heading_with_close(title, close, state.git_busy))
                .child(ui::dialog_description(move || {
                    t!("workspace.remove.path", path = &path)
                }))
                .child(ui::dialog_description(|| t!("workspace.remove.refNote")))
                .child(ui::dialog_description(|| t!("workspace.remove.localNote")))
                .child(dynamic(move || {
                    state.repository_edit_error.get().map(ui::dialog_error)
                }))
                .child(ui::dialog_form_actions(
                    ui::dialog_cancel()
                        .w(px(110.0))
                        .disabled(state.git_busy)
                        .on_press(close),
                    ui::dialog_danger()
                        .child(text(|| t!("common.remove")))
                        .disabled(state.git_busy)
                        .on_press(move || state.edit_repository(RepositoryEdit::Remove)),
                )),
            480.0,
            0.9,
            true,
        ))
}

fn workbench_activity(
    state: Workbench,
    sync: Sync,
    auto_refresh: crate::auto_refresh::Refresh,
) -> View {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(when(
            move || {
                !state.layout.navigator_visible.get()
                    && state.active_repository.with(Option::is_some)
            },
            move || hidden_sidebar_navigation(state),
        ))
        .child(state.updates.feedback(false))
        .child(sync.progress_controls())
        .child(auto_refresh.controls())
}

fn hidden_sidebar_navigation(state: Workbench) -> View {
    view()
        .flex_row()
        .gap_1()
        .child(
            crate::chrome::workbench_title_action()
                .child(text(|| t!("app.workbench.history")))
                .disabled(move || state.active_repository.with(Option::is_none))
                .on_press(move || state.navigate(false)),
        )
        .child(
            crate::chrome::workbench_title_action()
                .child(text(|| t!("app.workbench.changes")))
                .disabled(move || state.active_repository.with(Option::is_none))
                .on_press(move || state.navigate(true)),
        )
}

fn repository_context(
    repository: RepoRef,
    branches: branches::Branches,
    refresh: impl Fn() + Clone + 'static,
    activity: impl IntoElement,
) -> impl IntoElement {
    let uses_glass = crate::appearance::uses_glass();
    view()
        .h(px(52.0))
        .relative()
        .flex_none()
        .flex_row()
        .items_center()
        .gap_6()
        .px_5()
        .app_class(crate::ui::glass_class(
            "border-b border-workbench-divider bg-workbench-panel",
            "border-b border-workbench-glass-border bg-workbench-glass-panel",
        ))
        .child(when(uses_glass, || {
            [
                crate::ui::frost_layer("bg-linear-to-r from-workbench-frost-light to-transparent")
                    .left(px(0.0))
                    .top(px(0.0))
                    .w(relative(0.65))
                    .h_full(),
                crate::ui::frost_layer("bg-linear-to-r from-workbench-frost-rim to-transparent")
                    .left(px(0.0))
                    .right(px(0.0))
                    .top(px(0.0))
                    .h(px(1.0)),
            ]
        }))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w(px(0.0))
                .child(crate::chrome::icon(crate::chrome::glyph::FOLDER, 18.0))
                .child(
                    text(repository_name(&repository))
                        .app_class("text-[19px] font-bold")
                        .truncate(),
                ),
        )
        .child(branches.picker(refresh))
        .child(view().flex_1().min_w(px(0.0)))
        .child(activity)
}

fn repository_move_positions(
    repositories: &[RepoRef],
    id: &str,
    step: isize,
) -> Option<(usize, usize)> {
    let index = repositories.iter().position(|repo| repo.id == id)?;
    let next = index.checked_add_signed(step)?;
    (next < repositories.len()).then_some((index, next))
}

#[derive(Clone, PartialEq)]
struct RepositoryDrag {
    id: SharedString,
    source_index: usize,
    start_y: f32,
    center_y: f32,
}

const REPOSITORY_ROW_HEIGHT: f32 = 34.0;

fn repository_row(
    state: Workbench,
    entry: &TreeEntry,
    drag: Signal<Option<RepositoryDrag>>,
    drop_target: Signal<Option<usize>>,
) -> nsh_base::ContextMenuElement {
    let move_item = |label, step| {
        let id = entry.id.clone();
        let target = id.clone();
        menu_item()
            .app_class(theme_class(
                "cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 focus:bg-accent focus:text-accent-foreground disabled:opacity-50",
                "cursor-pointer disabled:cursor-default rounded-[4px] px-2 py-1 focus:bg-primary focus:text-primary-foreground disabled:text-muted-foreground",
            ))
            .disabled(move || !state.can_move_repository(&id, step))
            .on_select(move || state.move_repository(&target, step))
            .child(text(move || t!(label)))
    };
    let edit = entry.id.clone();
    let relink = entry.id.clone();
    let remove = entry.id.clone();
    let source = entry.id.clone();
    let hovered = entry.id.clone();
    let repository = state.sidebar_repository(&entry.id).map(|(_, repo)| repo);
    let missing = repository
        .as_ref()
        .is_some_and(|repo| repo.status == RepoStatus::Missing);
    let path = repository.map(|repo| repo.path).unwrap_or_default();
    crate::chrome::row_context_menu()
        .w_full()
        .min_w(px(0.0))
        .disabled(move || state.repository_edits_busy())
        .trigger(
            view()
                .app_class(theme_class(
                    "h-8 w-full min-w-0 flex-row items-center gap-2 overflow-hidden \
                     rounded-md border border-transparent px-2 group-hover:bg-sidebar-accent \
                     group-selected:border-workbench-outline group-selected:bg-workbench-selection group-selected:font-medium \
                     group-selected:group-hover:bg-workbench-selection group-focus-visible:outline-2 \
                     group-focus-visible:outline-workbench-outline group-focus-visible:outline-offset-[-2px]",
                    "h-8 w-full min-w-0 flex-row items-center gap-2 overflow-hidden \
                     rounded-[4px] border border-transparent px-2 group-hover:bg-sidebar-accent \
                     group-selected:border-workbench-outline group-selected:bg-workbench-selection group-selected:font-medium \
                     group-selected:group-hover:bg-workbench-selection group-focus-visible:outline-2 \
                     group-focus-visible:outline-workbench-outline group-focus-visible:outline-offset-[-2px]",
                ))
                .style_when(
                    move || {
                        drop_target.with(Option::is_some)
                            && drag.with(|source| source.as_ref().is_some_and(|source| source.id == hovered))
                    },
                    |style| style.bg(theme().accent),
                )
                // Observe the pointer so the enclosing tree still owns the click.
                .on_touch(move |event: &nsh_core::TouchEvent| {
                    if event.phase == nsh_core::TouchPhase::Start
                        && !state.repository_edits_busy()
                        && let Some(point) = event.points.first().filter(|point| {
                            point.changed && point.pointer_type == PointerType::Mouse
                        })
                        && let Some((source_index, _)) = state.sidebar_repository(&source)
                    {
                        let start_y = point.page.y.0;
                        drag.set(Some(RepositoryDrag {
                            id: source.clone(),
                            source_index,
                            start_y,
                            center_y: start_y + 14.0 - point.location.y.0,
                        }));
                        drop_target.set(None);
                    }
                })
                .tooltip(crate::chrome::tooltip_label(path))
                .style_when(move || missing, |style| style.opacity(0.65))
                .child(crate::chrome::icon(crate::chrome::glyph::FOLDER, 16.0))
                .child(text(entry.label.clone()).flex_1().min_w(px(0.0)).truncate()),
        )
        .child(move_item("app.sidebar.moveUp", -1))
        .child(move_item("app.sidebar.moveDown", 1))
        .child(missing.then(|| {
            crate::chrome::row_menu_item()
                .on_select(move || state.relink_sidebar_repository(&relink))
                .child(text(|| t!("workspace.menu.relink")))
        }))
        .child(
            crate::chrome::row_menu_item()
                .on_select(move || state.open_sidebar_repository_editor(&edit, false))
                .child(text(|| t!("app.sidebar.editRepository"))),
        )
        .child(menu_separator().app_class("my-1 h-px bg-border"))
        .child(
            menu_item()
                .destructive(true)
                .app_class(theme_class(
                    "cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 text-destructive focus:bg-accent",
                    "cursor-pointer disabled:cursor-default rounded-[4px] px-2 py-1 text-destructive focus:bg-destructive-solid focus:text-destructive-foreground",
                ))
                .on_select(move || state.open_sidebar_repository_editor(&remove, true))
                .child(text(|| t!("app.sidebar.removeFromWorkspace"))),
        )
}

fn sidebar(
    state: Workbench,
    show_changes: Signal<bool>,
    changes: changes::Changes,
    menus: DesktopMenus,
    interactive_rebase: crate::interactive_rebase::InteractiveRebase,
) -> impl IntoElement {
    let drag = signal(None::<RepositoryDrag>);
    let drop_target = signal(None::<usize>);
    let drag_focus = element_ref();
    let cancel_drag = move || {
        drag.set(None);
        drop_target.set(None);
    };
    effect(move || {
        state.active_workspace.get();
        state.repository_editor.with(|_| {});
        state.new_workspace_open.get();
        state.git_busy.get();
        cancel_drag();
    });
    nsh_core::element::desktop::current_window().on_focus_change(move |focused| {
        if !focused {
            cancel_drag();
        }
    });
    let transfer = menus.transfer;
    let resource_monitor = crate::resource_monitor::ResourceMonitor::new(move || {
        menus.settings.show_resource_usage() && state.layout.navigator_visible.get()
    });
    let remotes = crate::remotes::Remotes::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
    );
    let repositories = computed(move || {
        let active = state.active_workspace.get();
        state.workspaces.with(|workspaces| {
            workspaces
                .iter()
                .find(|workspace| Some(workspace.id.as_str()) == active.as_deref())
                .map_or_else(Vec::new, |workspace| workspace.repos.clone())
        })
    });
    let tree_handle = component_ref::<Tree>();
    effect(move || {
        repositories.with(|_| {});
        let Some(id) = state
            .active_repository
            .with(|repo| repo.as_ref().map(|repo| repo.id.clone()))
        else {
            return;
        };
        after_answer(move || {
            if state
                .active_repository
                .with_untracked(|repo| repo.as_ref().is_some_and(|repo| repo.id == id))
                && let Some(api) = tree_handle.api::<TreeApi>()
            {
                api.reveal_item(id);
            }
        });
    });
    let selected_workspace = computed(move || {
        let active = state.active_workspace.get();
        state.workspaces.with(|workspaces| {
            workspaces
                .iter()
                .find(|workspace| Some(workspace.id.as_str()) == active.as_deref())
                .map(|workspace| (workspace.name.clone(), workspace.repos.len()))
        })
    });
    let refresh = move || state.refresh_view(changes);
    let locate = move |sha| state.locate_commit(sha);
    let uses_glass = crate::appearance::uses_glass();
    let uses_native_glass = crate::appearance::uses_native_glass();
    view()
        .element_ref(&drag_focus)
        .relative()
        .flex_1()
        .min_h(px(0.0))
        .macos_backdrop(move || {
            uses_native_glass().then(|| {
                let mut backdrop = nsh_core::MacOsBackdrop::default();
                backdrop.material = nsh_core::MacOsBackdropMaterial::Sidebar;
                backdrop.blending = nsh_core::MacOsBackdropBlending::BehindWindow;
                backdrop.state = nsh_core::MacOsBackdropState::FollowsWindowActiveState;
                backdrop
            })
        })
        .app_class(crate::ui::glass_class(
            "border-r border-workbench-divider bg-workbench-sidebar",
            "border-r border-workbench-glass-border bg-linear-to-b from-workbench-glass-sidebar via-workbench-frost-mid to-workbench-frost-edge",
        ))
        .child(when(uses_glass, || [
            crate::ui::frost_layer("bg-radial from-workbench-frost-light to-transparent to-72%")
                .left(px(0.0)).top(px(0.0)).w_full().h(relative(0.64)),
            crate::ui::frost_layer("bg-radial from-workbench-frost-shade to-transparent to-72%")
                .left(px(0.0)).bottom(px(0.0)).w_full().h(relative(0.64)),
            crate::ui::frost_layer("bg-linear-to-b from-workbench-frost-rim via-workbench-frost-rim to-transparent")
                .left(px(0.0)).top(px(0.0)).bottom(px(0.0)).w(px(1.0)),
        ]))
        .focusable(move || drop_target.with(Option::is_some))
        .on_key_down(move |event: &KeyEvent| {
            if event.key.as_ref() == "Escape" && drag.with_untracked(Option::is_some) {
                cancel_drag();
                if let Some(api) = tree_handle.api::<TreeApi>() {
                    api.focus();
                }
            }
        })
        .on_mouse_move(move |event: &MouseEvent| {
            if event.pressed_button != Some(MouseButton::Left) {
                if drag.with_untracked(Option::is_some) {
                    cancel_drag();
                }
                return;
            }
            let Some(source) = drag.get_untracked() else { return; };
            if drop_target.with_untracked(Option::is_none) {
                if (event.page_position.y.0 - source.start_y).abs() < 5.0 {
                    return;
                }
                state.select_repository(&source.id);
                // The repository tree's virtual rows can change during the drag.
                // Keep Escape on the stable sidebar until the pointer is released.
                after_answer(move || {
                    if drop_target.with_untracked(Option::is_some) {
                        drag_focus.focus();
                    }
                });
            }
            let count = repositories.with_untracked(Vec::len);
            if count > 0 {
                drop_target.set(Some(repository_drag_position(
                    source.source_index, source.center_y, event.page_position.y.0, count,
                )));
            }
        })
        .on_mouse_leave(move |_: &MouseEvent| cancel_drag())
        .on_mouse_up(move |event: &MouseEvent| {
            if event.button != Some(MouseButton::Left) {
                return;
            }
            let source = drag.get_untracked();
            let target = drop_target.get_untracked();
            cancel_drag();
            if let Some((source, target)) = source.zip(target) {
                state.reorder_repository(&source.id, |repos, _| (target < repos.len()).then_some(target));
                if let Some(api) = tree_handle.api::<TreeApi>() {
                    api.focus();
                }
            }
        })
        .child(
            view().flex_none().gap_2().p_3()
                .child(text(|| t!("menu.menus.workspace")).app_class("text-[13px] font-semibold"))
                .child(
                    crate::chrome::popup_menu()
                        .trigger(
                            button()
                                .disabled(move || state.creating_workspace.get() || state.workspaces.with(Vec::is_empty))
                                .app_class(crate::ui::glass_class(
                                    "cursor-pointer disabled:cursor-default h-9 flex-row items-center gap-2 rounded-md border border-workbench-divider bg-workbench-panel px-2 hover:bg-accent focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px]",
                                    "cursor-pointer disabled:cursor-default h-9 flex-row items-center gap-2 rounded-md border border-workbench-glass-border bg-workbench-glass-control px-2 hover:bg-workbench-glass-control-hover focus-visible:outline-2 focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px]",
                                ))
                                .tooltip(crate::chrome::tooltip_label(move || {
                                    selected_workspace.with(|entry| match entry {
                                        Some((_, 1)) => t!("app.sidebar.oneRepository"),
                                        Some((_, count)) => t!("app.sidebar.repositoryCount", count = count),
                                        None => t!("app.sidebar.chooseWorkspace"),
                                    })
                                }))
                                .child(crate::chrome::icon(crate::chrome::glyph::WORKSPACE, 16.0))
                                .child(text(move || {
                                    selected_workspace.with(|entry| entry.as_ref().map(|(name, _)| name.clone()).unwrap_or_else(|| t!("app.sidebar.workspaces")))
                                }).app_class("text-[14px] font-medium").flex_1().min_w(px(0.0)).truncate())
                                .child(crate::chrome::icon(crate::chrome::glyph::CHEVRON, 13.0)),
                        )
                        .child(dynamic(move || {
                            let active = state.active_workspace.get();
                            view().children(state.workspaces.get().into_iter().map(move |workspace| {
                                let checked = Some(workspace.id.as_str()) == active.as_deref();
                                menu_item()
                                    .checked(checked)
                                    .app_class(theme_class(
                                        "cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 focus:bg-accent",
                                        "cursor-pointer disabled:cursor-default rounded-[4px] px-2 py-1 checked:bg-row-selection checked:text-accent-text focus:bg-primary focus:text-primary-foreground",
                                    ))
                                    .on_select(move || state.select_workspace(&workspace.id))
                                    .child(text(workspace.name))
                            }))
                        })),
                )
                .child(dynamic(move || {
                    selected_workspace.with(Option::is_some).then(|| {
                        view().gap_1()
                            .child(text(|| t!("app.sidebar.repositories")).app_class("pt-2 text-[13px] font-semibold"))
                            .child(dynamic(move || {
                                repositories.with(Vec::is_empty).then(|| {
                                    text(|| t!("workspace.tabs.empty"))
                                        .app_class("px-1.5 py-1 text-[11px] text-workbench-muted")
                                })
                            }))
                            .child(
                                tree()
                                    .component_ref(&tree_handle)
                                    .accessibility_label(|| Some(t!("app.sidebar.repositories").into()))
                                    .render_item(move |entry: &TreeEntry| repository_row(state, entry, drag, drop_target))
                                    .item_class("group cursor-pointer disabled:cursor-default h-[34px] justify-center")
                                    .items(move || {
                                        repositories.with(|repos| {
                                            let mut ordered: Vec<_> = repos.iter().collect();
                                            if let Some((source, target)) = drag.get().zip(drop_target.get())
                                                && let Some(from) = ordered.iter().position(|repo| repo.id == source.id.as_ref())
                                                && target < ordered.len()
                                            {
                                                let moved = ordered.remove(from);
                                                ordered.insert(target, moved);
                                            }
                                            ordered.into_iter().map(|repo| {
                                                let missing = repo.status == RepoStatus::Missing;
                                                let mut label = repository_name(repo);
                                                if missing {
                                                    label.push_str(&format!(" ({})", t!("workspace.tabs.missing")));
                                                }
                                                TreeItem::new(repo.id.clone(), label).disabled(missing)
                                            }).collect::<Vec<_>>()
                                        })
                                    })
                                    .selected(move || {
                                        SelectValue::from(state.active_repository.with(|repo| {
                                            repo.as_ref().map(|repo| SharedString::from(repo.id.clone()))
                                        }))
                                    })
                                    .on_selected_change(move |id: &SharedString| state.select_repository(id.as_ref()))
                                    .h(move || px((repositories.with(Vec::len).min(4) as f32) * REPOSITORY_ROW_HEIGHT))
                                    .flex_none(),
                            )
                            .child(view().h(px(1.0)).my_1().app_class(crate::ui::glass_class(
                                "bg-workbench-divider",
                                "bg-workbench-glass-border",
                            )))
                            .child(
                                crate::chrome::navigation_button()
                                    .disabled(move || state.active_repository.with(Option::is_none))
                                    .selected(move || !show_changes.get())
                                    .child(crate::chrome::icon(crate::chrome::glyph::CLOCK, 14.0))
                                    .child(text(|| t!("app.workbench.history")))
                                    .on_press(move || state.navigate(false)),
                            )
                            .child(
                                crate::chrome::navigation_button()
                                    .disabled(move || state.active_repository.with(Option::is_none))
                                    .selected(show_changes)
                                    .child(crate::chrome::icon(crate::chrome::glyph::DIFF, 14.0))
                                    .child(text(|| t!("app.workbench.changes")).flex_1())
                                    .child(dynamic(move || changes.change_count().map(|count| {
                                        text(count.to_string()).app_class("min-w-5 rounded-full bg-workbench-badge px-1.5 text-center text-[11px] font-semibold text-workbench-ink")
                                    })))
                                    .on_press(move || state.navigate(true)),
                            )
                            .child(view().h(px(1.0)).mt_1().app_class(crate::ui::glass_class(
                                "bg-workbench-divider",
                                "bg-workbench-glass-border",
                            )))
                    })
                })),
        )
        .child(
            view().flex_1().min_h(px(0.0)).child(
                scroll().flex_1().min_h(px(0.0))
                    .style_when(move || state.active_repository.with(Option::is_none), |style| style.hidden())
                    .child(
                        view().gap_1().px_3().pb_2()
                            .child(branches::panel(
                                menus.branch_actions,
                                locate,
                                refresh,
                                menus.sync,
                                menus.tags,
                                interactive_rebase,
                            ))
                            .child(menus.stashes.sidebar(refresh))
                            .child(menus.tags.panel(move || state.resources.with(|resources| resources.tags.clone()), locate, refresh))
                            .child(menus.worktrees.sidebar(refresh, move |repo| state.repository_created(repo)))
                            .child(menus.submodules.sidebar(refresh))
                            .child(remotes.controls(refresh, move |name| {
                                let _ = menus.sync.fetch_remote(name, refresh);
                            })),
                    ),
            ),
        )
        .child(resource_monitor.footer())
        .child(transfer.dialogs(move |workspace| {
            let id = workspace.id.clone();
            state.workspaces.update(|items| {
                items.push(workspace);
                sort_workspaces(items);
            });
            state.select_workspace(&id);
        }))
        .child(dynamic(move || {
            state.repository_editor.get().map(|repo| repository_editor(state, repo))
        }))
}

fn repository_drag_position(source: usize, center_y: f32, pointer_y: f32, count: usize) -> usize {
    let rows = ((pointer_y - center_y) / REPOSITORY_ROW_HEIGHT).trunc() as isize;
    source
        .saturating_add_signed(rows)
        .min(count.saturating_sub(1))
}

#[allow(clippy::too_many_arguments)]
fn history(
    state: Workbench,
    commit_actions: crate::commit_actions::CommitActions,
    branches: branches::Branches,
    tags: crate::tags::Tags,
    sync: Sync,
    changes: changes::Changes,
    interactive_rebase: crate::interactive_rebase::InteractiveRebase,
    activity: impl IntoElement,
    refresh: impl Fn() + Clone + 'static,
    finished: impl Fn(Option<String>) + Copy + 'static,
) -> impl IntoElement {
    let uses_radix = crate::appearance::uses_radix();
    let list_ref = element_ref();
    let visible_rows = signal(8_usize);
    let list_width = signal(0.0_f32);
    let keys = KeyCapture::keys(
        ["up", "down", "pageup", "pagedown", "home", "end"]
            .into_iter()
            .filter_map(|key| nsh_core::keymap::Keystroke::parse(key, os()).ok()),
    );
    let search = crate::history_search::HistorySearch::new(state.active_repository);
    effect(move || {
        let Some(target) = state.locating_commit.get() else {
            return;
        };
        if let Some(index) = state
            .commits
            .with(|commits| commits.iter().position(|commit| commit.sha == target))
        {
            if !state.layout.focused.get() {
                list_ref.scroll_to_index(index as u32, Percentage(0.5), px(0.0), false);
                state.locating_commit.set(None);
            }
        } else if !state.loading_more.get() {
            if state.history_cursor.with(Option::is_some) {
                state.load_more();
            } else {
                state.locating_commit.set(None);
            }
        }
    });
    let row_art = computed(move || state.commits.with(|commits| route(commits)));
    let width = computed(move || {
        state
            .commits
            .with(|commits| history_view::graph_width(commits))
    });
    let current_head_sha = computed(move || {
        state
            .branches
            .with(|branches| {
                branches
                    .iter()
                    .find(|branch| branch.is_current)
                    .map(|branch| branch.last_commit_sha.as_str())
                    .filter(|sha| !sha.is_empty())
                    .map(|sha| SharedString::from(sha.to_owned()))
            })
            .or_else(|| {
                changes
                    .working_copy()
                    .map(|wc| wc.sha)
                    .filter(|sha| !sha.is_empty())
                    .map(SharedString::from)
            })
    });
    let head_reachable = computed(move || {
        if search.has_query() {
            return None;
        }
        let head = current_head_sha.get()?;
        state.commits.with(|commits| {
            if !commits.iter().any(|commit| commit.sha == head.as_ref()) {
                return None;
            }
            let parents: std::collections::HashMap<&str, &[String]> = commits
                .iter()
                .map(|c| (c.sha.as_str(), c.parents.as_slice()))
                .collect();
            let mut visited = HashSet::new();
            let mut stack = vec![head.as_ref()];
            while let Some(sha) = stack.pop() {
                if !visited.insert(sha.to_owned()) {
                    continue;
                }
                if let Some(ps) = parents.get(sha) {
                    for parent in *ps {
                        stack.push(parent.as_str());
                    }
                }
            }
            Some(visited)
        })
    });
    let has_head_fixups = computed(move || {
        if search.has_query() {
            return false;
        }
        let Some(head) = current_head_sha.get() else {
            return false;
        };
        state.commits.with(|commits| {
            let by_sha: std::collections::HashMap<&str, &gitwave_core::domain::history::CommitSummary> = commits
                .iter()
                .map(|c| (c.sha.as_str(), c))
                .collect();
            let mut linear = Vec::new();
            let mut cursor = Some(head.as_ref());
            while let Some(sha) = cursor {
                if linear.len() >= gitwave_core::application::desktop_services::MAX_FIXUP_SCAN_COMMITS {
                    break;
                }
                let Some(commit) = by_sha.get(sha).copied() else {
                    break;
                };
                if commit.parents.len() > 1 {
                    break;
                }
                linear.push(
                    gitwave_core::application::desktop_services::InteractiveRebaseTodo {
                        oid: commit.sha.clone(),
                        summary: commit.message_summary.clone(),
                        action: gitwave_core::application::desktop_services::InteractiveRebaseAction::Pick,
                        message: None,
                    },
                );
                cursor = commit.parents.first().map(String::as_str);
            }
            linear.reverse();
            gitwave_core::application::desktop_services::has_matchable_autosquash_todos(&linear)
        })
    });
    let current_branch = computed(move || {
        state.branches.with(|branches| {
            branches
                .iter()
                .find(|branch| {
                    branch.is_current
                        && branch.kind == gitwave_core::domain::branch::BranchKind::Local
                })
                .map(|branch| SharedString::from(branch.name.clone()))
        })
    });
    let can_write = move || {
        !state.show_changes.get()
            && !state.git_busy.get()
            && !sync.busy.get()
            && changes.index_idle()
            && state.active_repository.with(|repo| {
                repo.as_ref()
                    .is_some_and(|repo| repo.status == RepoStatus::Active)
            })
    };
    let list = virtual_list(
        move || state.commits.with(Vec::len),
        move |row| {
            let commit = computed(move || {
                state
                    .commits
                    .with(|commits| commits.get(row.index()).cloned())
            });
            let trigger = button()
                .w_full()
                .h(px(history_view::HISTORY_ROW_HEIGHT))
                .flex_row()
                .items_center()
                .app_class(
                    "group/history-row cursor-pointer disabled:cursor-default rounded-sm hover:bg-accent selected:bg-workbench-selection \
                     selected:hover:bg-workbench-selection selected:outline-1 selected:outline-workbench-outline \
                     selected:outline-offset-[-2px] focus-visible:outline-2 focus-visible:outline-workbench-outline \
                     focus-visible:outline-offset-[-3px]",
                )
                .border_l(px(history_view::ROW_ACCENT_BORDER_WIDTH))
                .border_color(move || {
                    let selected = state.selected_commit.get();
                    let current = current_head_sha.get();
                    let matched = search.has_query()
                        && commit.with(|commit| {
                            commit
                                .as_ref()
                                .is_some_and(|commit| search.match_shas().contains(&commit.sha))
                        });
                    let head = selected.is_none()
                        && commit.with(|commit| {
                            commit
                                .as_ref()
                                .is_some_and(|commit| current.as_deref() == Some(commit.sha.as_str()))
                        });
                    if matched || head {
                        let theme = theme();
                        theme.color("workbench-outline").unwrap_or(theme.ring)
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .style_when(
                    move || {
                        search.has_query()
                            && commit.with(|commit| {
                                commit.as_ref().is_some_and(|commit| {
                                    !search.match_shas().contains(&commit.sha)
                                })
                            })
                    },
                    |style| style.opacity(0.45),
                )
                .selected(move || {
                    let selected = state.selected_commit.get();
                    state.commits.with(|commits| {
                        commits
                            .get(row.index())
                            .is_some_and(|commit| Some(commit.sha.as_str()) == selected.as_deref())
                    })
                })
                .child(
                    canvas(move || {
                        let index = row.index();
                        let current = current_head_sha.get();
                        state.commits.with(|commits| {
                            row_art.with(|art| {
                                commits
                                    .get(index)
                                    .zip(art.get(index))
                                    .map(|(commit, row)| {
                                        let head =
                                            current.as_deref() == Some(commit.sha.as_str());
                                        history_view::graph_row(commit, row, head, uses_radix())
                                    })
                                    .unwrap_or_default()
                            })
                        })
                    })
                    .w(move || px(width.get()))
                    .h(px(history_view::HISTORY_ROW_HEIGHT))
                    .flex_none(),
                )
                .child(history_view::commit_columns(commit, list_width))
                .on_press(move || {
                    if let Some(sha) = state.commits.with_untracked(|commits| {
                        commits.get(row.index()).map(|commit| commit.sha.clone())
                    }) {
                        state.select_commit(sha);
                        list_ref.focus();
                    }
                });
            commit_actions
                .history_menu(
                    trigger,
                    commit,
                    can_write,
                    move || changes.fixup_availability(),
                    move || changes.commit_target_untracked(),
                    head_reachable,
                    current_head_sha,
                    current_branch,
                    move |sha| branches.open_from(sha),
                    move |sha| tags.open_at(sha),
                    move |sha| state.select_commit(sha),
                    finished,
                )
                .into_element()
        },
    )
    .estimated_item_size(px(history_view::HISTORY_ROW_HEIGHT))
    .element_ref(&list_ref)
    .focusable(true)
    .capture_keys(keys)
    .on_viewable_items_change(move |rows: &ViewableItems| {
        let indices = rows.indices();
        visible_rows.set(indices.clone().count().max(1));
        if !indices.is_empty()
            && indices.end().saturating_add(8) >= state.commits.with_untracked(Vec::len)
        {
            state.load_more();
        }
    })
    .on_key_down(move |event: &KeyEvent| {
        let selected = state.selected_commit.get_untracked();
        let selection = state.commits.with_untracked(|commits| {
            let last = commits.len().checked_sub(1)?;
            let index = commits
                .iter()
                .position(|commit| Some(commit.sha.as_str()) == selected.as_deref())
                .unwrap_or(0);
            let page = visible_rows.get_untracked();
            let next = match event.key.as_ref() {
                "ArrowUp" => index.saturating_sub(1),
                "ArrowDown" => index.saturating_add(1).min(last),
                "PageUp" => index.saturating_sub(page),
                "PageDown" => index.saturating_add(page).min(last),
                "Home" => 0,
                "End" => last,
                _ => return None,
            };
            Some((next as u32, commits[next].sha.clone()))
        });
        if let Some((index, sha)) = selection {
            list_ref.scroll_to_index(index, Percentage(0.5), px(0.0), false);
            state.select_commit(sha);
        }
    })
    .flex_1()
    .min_h(px(0.0));

    let uses_glass = crate::appearance::uses_glass();
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            view()
                .relative()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(52.0))
                .flex_none()
                .px_3()
                .app_class(crate::ui::glass_class(
                    "border-b border-workbench-divider bg-workbench-panel",
                    "border-b border-workbench-glass-border bg-workbench-glass-panel",
                ))
                .child(when(uses_glass, || {
                    [
                        crate::ui::frost_layer(
                            "bg-linear-to-r from-workbench-frost-light to-transparent",
                        )
                        .left(px(0.0))
                        .top(px(0.0))
                        .w(relative(0.65))
                        .h_full(),
                        crate::ui::frost_layer(
                            "bg-linear-to-r from-workbench-frost-rim to-transparent",
                        )
                        .left(px(0.0))
                        .right(px(0.0))
                        .top(px(0.0))
                        .h(px(1.0)),
                    ]
                }))
                .child(state.layout.navigator_button())
                .child(text(|| t!("app.workbench.history")).app_class("text-[19px] font-semibold"))
                .child(when(
                    move || state.active_repository.with(Option::is_some),
                    move || {
                        view()
                            .flex_row()
                            .min_w(px(0.0))
                            .items_center()
                            .gap_2()
                            .child(
                                view()
                                    .h(px(18.0))
                                    .w(px(1.0))
                                    .app_class(crate::ui::glass_class(
                                        "bg-workbench-divider",
                                        "bg-workbench-glass-border",
                                    ))
                                    .flex_none(),
                            )
                            .child(crate::chrome::icon(crate::chrome::glyph::FOLDER, 15.0))
                            .child(
                                text(move || {
                                    state.active_repository.with(|repo| {
                                        repo.as_ref().map(repository_name).unwrap_or_default()
                                    })
                                })
                                .app_class("text-[13px] font-medium")
                                .min_w(px(0.0))
                                .truncate(),
                            )
                            .child(branches.picker(refresh.clone()))
                    },
                ))
                .child(view().flex_1().min_w(px(0.0)))
                .child(when(
                    move || has_head_fixups.get(),
                    move || {
                        crate::chrome::panel_action()
                            .child(text(|| t!("branches.irebase.applyAllFixups")))
                            .disabled(move || !can_write())
                            .on_press(move || interactive_rebase.open_apply_fixups())
                    },
                ))
                .child(activity)
                .child(
                    view()
                        .app_class(crate::ui::glass_class(
                            "rounded-md border border-workbench-divider bg-popover",
                            "rounded-md border border-workbench-glass-border bg-workbench-glass-control",
                        ))
                        .child(search.toggle_button()),
                )
                .child(
                    view()
                        .app_class(crate::ui::glass_class(
                            "rounded-md border border-workbench-divider bg-popover",
                            "rounded-md border border-workbench-glass-border bg-workbench-glass-control",
                        ))
                        .child(
                            state.layout.focus_button(move || {
                                state.active_repository.with(Option::is_some)
                            }),
                        ),
                ),
        )
        .child(search.panel(move |sha| state.locate_commit(sha)))
        .child(state.layout.panes(
            Divider::History,
            history_view::commit_table(list, list_width, width),
            inspector(state, commit_actions, finished),
        ))
        .child(commit_actions.dialog(finished))
}

pub(crate) fn empty_state(title: &'static str, description: &'static str) -> impl IntoElement {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_1()
        .p_4()
        .child(text(move || t!(title)).app_class("text-[14px]"))
        .child(text(move || t!(description)).app_class("text-[12px] text-muted-foreground"))
}

fn inspector(
    state: Workbench,
    commit_actions: crate::commit_actions::CommitActions,
    finished: impl Fn(Option<String>) + Copy + 'static,
) -> impl IntoElement {
    let blame = crate::blame::Blame::new(state.active_repository, state.selected_file);
    let expanded = signal(false);
    let file_statuses = computed(move || {
        state.details.with(|details| {
            details
                .as_ref()
                .map(|details| history_view::file_tree_statuses(&details.files))
                .unwrap_or_default()
        })
    });
    effect(move || {
        state.selected_commit.get();
        expanded.set(false);
    });
    dynamic(move || {
        if !state.details.with(Option::is_some) {
            let loading = state.selected_commit.with(Option::is_some);
            return if loading {
                view()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(text(|| t!("commits.header.loading")))
                    .into_element()
            } else {
                empty_state(
                    "app.emptyState.noCommitTitle",
                    "app.emptyState.noCommitDescription",
                )
                .into_element()
            };
        }

        view()
            .flex_1()
            .min_h(px(0.0))
            .child(view().gap_1().px_3().py_2().app_class("border-b border-workbench-divider bg-workbench-panel")
                .child(view().flex_row().items_center().justify_between().gap_2()
                    .child(crate::chrome::title_action().h(px(32.0)).px_0().flex_1().min_w(px(0.0))
                        .accessibility_label(move || Some(if expanded.get() {
                            t!("commits.header.collapseMessage")
                        } else {
                            t!("commits.header.expandMessage")
                        }.into()))
                        .child(crate::chrome::disclosure_icon(move || expanded.get(), 12.0))
                        .child(text(move || state.details.with(|details| details.as_ref().and_then(|details| details.message_full.lines().next()).unwrap_or_default().to_string()))
                            .app_class("text-[18px] font-semibold text-foreground").truncate())
                        .on_press(move || expanded.update(|shown| *shown = !*shown)),
                    )
                    .child(commit_actions.controls(finished)),
                )
                .child(text(move || state.details.with(|details| {
                    details.as_ref().map_or_else(String::new, |details| {
                        let sha = details.sha.get(..8).unwrap_or(&details.sha);
                        let time = history_timestamp(details.time).unwrap_or_default();
                        let author = if details.author_email.is_empty() {
                            details.author.clone()
                        } else {
                            format!("{} <{}>", details.author, details.author_email)
                        };
                        format!("{sha}  ·  {author}  ·  {time}")
                    })
                })).app_class("text-xs text-workbench-muted").truncate())
                .child(dynamic(move || expanded.get().then(|| {
                    scroll().max_h(px(140.0)).child(text(move || state.details.with(|details| {
                        details.as_ref().map(|details| details.message_full.clone()).unwrap_or_default()
                    })).select_text())
                }))),
            )
            .child(state.layout.panes(
                Divider::HistoryFiles,
                view().flex_1().min_h(px(0.0)).bg(move || theme().popover)
                    .child(view().h(px(40.0)).justify_center().px_3()
                        .app_class("border-b border-workbench-divider bg-workbench-panel")
                        .child(text(move || state.details.with(|details| {
                            let count = details.as_ref().map_or(0, |details| details.files.len());
                            if count == 1 {
                                t!("diff.toolbar.filesChanged_one", count = count)
                            } else {
                                t!("diff.toolbar.filesChanged_other", count = count)
                            }
                        })).app_class("font-semibold")),
                    )
                    .child(tree()
                        .item_class(
                            "cursor-pointer disabled:cursor-default h-7 justify-center rounded-sm px-2 font-mono hover:bg-accent selected:bg-workbench-selection \
                             selected:hover:bg-workbench-selection selected:outline-1 selected:outline-workbench-outline \
                             selected:outline-offset-[-2px] focus-visible:outline-2 focus-visible:outline-workbench-outline \
                             focus-visible:outline-offset-[-3px]",
                        )
                        .render_item(move |entry: &TreeEntry| {
                            let status = file_statuses.with(|statuses| statuses.get(&entry.id).cloned());
                            history_view::file_tree_row(entry, state.expanded_files, status)
                        })
                        .accessibility_label(|| Some(t!("app.workbench.files").into()))
                        .items(state.file_items)
                        .expanded(move || Some(state.expanded_files.get()))
                        .on_expanded_change(move |paths: &Vec<SharedString>| state.expanded_files.set(paths.clone()))
                        .selected(move || SelectValue::from(state.file_tree_selection.get()))
                        .on_selected_change(move |file: &SharedString| state.select_file(file))
                        .flex_1(),
                    ),
                blame.pane(move || view()
                    .flex_1().min_h(px(0.0))
                    .child(view().flex_row().items_center().h(px(40.0)).flex_none().gap_2()
                        .app_class("border-b border-workbench-divider bg-workbench-panel").px_3()
                        .child(text(move || state.selected_file.get().unwrap_or_else(|| t!("app.workbench.displayDiff").into())).truncate().flex_1())
                        .child(dynamic(move || {
                            let selected = state.selected_file.get()?;
                            let preview_counts = state.diff.with(|diff| {
                                let preview = diff.as_ref()?;
                                preview
                                    .diff
                                    .files
                                    .iter()
                                    .find(|item| item.path == selected.as_ref())?;
                                preview.selected_line_counts
                            });
                            let (additions, deletions) = preview_counts.or_else(|| {
                                state.details.with(|details| {
                                    let file = details
                                        .as_ref()?
                                        .files
                                        .iter()
                                        .find(|item| item.path == selected.as_ref())?;
                                    file.line_counts()
                                })
                            })?;
                            if additions == 0 && deletions == 0 {
                                return None;
                            }
                            Some(view().flex_row().gap_2()
                                .child(text(format!("+{additions}")).app_class("text-[11px]"))
                                .child(text(format!("-{deletions}")).app_class("text-[11px] text-destructive")))
                        }))
                        .child(blame.button())
                        .child(crate::chrome::diff_mode_button(state.split)
                            .h(px(28.0)).px_2p5().items_center().justify_center()
                            .child(crate::chrome::icon(crate::chrome::glyph::COLUMNS, 13.0))
                        ),
                    )
                    .child(dynamic(move || {
                        state.diff.with(|diff| diff.as_ref().is_some_and(|preview| preview.truncated))
                            .then(|| text(|| t!("diff.preview.truncated")))
                    }))
                    .child(crate::image_diff::with_preview(
                        state.context,
                        state.active_repository,
                        state.selected_file,
                        state.diff,
                        move || history_view::diff_panel(state.selected_file, state.diff, state.split),
                    )),
                ),
            ))
            .into_element()
    })
}

pub(crate) fn repository_name(repository: &RepoRef) -> String {
    repository.nickname.clone().unwrap_or_else(|| {
        Path::new(&repository.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&repository.path)
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use nsh_core::desktop::{Key, MenuRole};

    use super::{REPOSITORY_ROW_HEIGHT, repository_drag_position};

    #[test]
    fn edit_roles_bind_command_copy_and_paste_on_macos() {
        let copy = MenuRole::Copy.shortcut(true).expect("copy shortcut");
        let paste = MenuRole::Paste.shortcut(true).expect("paste shortcut");
        assert!(copy.meta && !copy.ctrl && !copy.shift);
        assert_eq!(copy.key, Key::Char('c'));
        assert!(paste.meta && !paste.ctrl && !paste.shift);
        assert_eq!(paste.key, Key::Char('v'));
        for role in [
            MenuRole::Undo,
            MenuRole::Redo,
            MenuRole::Cut,
            MenuRole::SelectAll,
        ] {
            assert!(role.shortcut(true).is_some(), "{role:?} has a mac shortcut");
        }
    }

    #[test]
    fn repository_drag_changes_order_after_crossing_the_next_row_center() {
        let center = 48.0;
        let next = center + REPOSITORY_ROW_HEIGHT;
        let previous = center - REPOSITORY_ROW_HEIGHT;
        assert_eq!(repository_drag_position(1, center, next - 1.0, 4), 1);
        assert_eq!(repository_drag_position(1, center, next, 4), 2);
        assert_eq!(repository_drag_position(1, center, previous + 1.0, 4), 1);
        assert_eq!(repository_drag_position(1, center, previous, 4), 0);
        assert_eq!(repository_drag_position(1, center, 300.0, 4), 3);
    }
}
