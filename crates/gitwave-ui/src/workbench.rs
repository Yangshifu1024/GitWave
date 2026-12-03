use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use gitwave_core::application::{AppContext, create_workspace, set_active_repo};
use gitwave_core::domain::branch::BranchInfo;
use gitwave_core::domain::error_codes::git::HISTORY_CURSOR_EXPIRED;
use gitwave_core::domain::history::{CommitDetails, CommitSummary};
use gitwave_core::domain::history_graph::route;
use gitwave_core::domain::workspace::{RepoRef, Workspace};
use gitwave_core::infrastructure::git::diff_preview::DiffPreview;
use nsh_base::{
    SelectItem, SelectValue, TreeItem, button, dialog, h_resizable, resizable_panel, select, theme,
    tree, v_resizable,
};
use nsh_core::element::input;
use nsh_core::file_dialog::OpenDialog;
use nsh_core::prelude::*;

use crate::{branches, catalog, changes, history_view};

const NEW_WORKSPACE: &str = "nsh:new-workspace";

#[derive(Clone, Copy)]
struct Workbench {
    context: Signal<Option<AppContext>>,
    workspaces: Signal<Vec<Workspace>>,
    active_workspace: Signal<Option<SharedString>>,
    active_repository: Signal<Option<RepoRef>>,
    branches: Signal<Vec<BranchInfo>>,
    commits: Signal<Vec<CommitSummary>>,
    history_cursor: Signal<Option<String>>,
    selected_commit: Signal<Option<String>>,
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
    adding_repository: Signal<bool>,
    new_workspace_open: Signal<bool>,
    new_workspace_name: Signal<String>,
    creating_workspace: Signal<bool>,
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

impl Workbench {
    fn new() -> Self {
        Self {
            context: signal_with(None, SignalEquals::Never),
            workspaces: signal(Vec::new()),
            active_workspace: signal(None),
            active_repository: signal(None),
            branches: signal(Vec::new()),
            commits: signal(Vec::new()),
            history_cursor: signal(None),
            selected_commit: signal(None),
            details: signal(None),
            selected_file: signal(None),
            file_items: signal(Vec::new()),
            file_tree_selection: signal(None),
            expanded_files: signal(Vec::new()),
            diff: signal_with(None, SignalEquals::Never),
            split: signal(false),
            status: signal("Opening workspaces…".into()),
            loading_more: signal(false),
            git_busy: signal(false),
            adding_repository: signal(false),
            new_workspace_open: signal(false),
            new_workspace_name: signal(String::new()),
            creating_workspace: signal(false),
            repository_request: signal(0),
            selections: stored(HashMap::new()),
            commit_request: signal(0),
            file_request: signal(0),
        }
    }

    fn error(self, error: impl std::fmt::Display) {
        self.status.set(error.to_string().into());
    }

    fn open_catalog(self) {
        spawn(async move {
            match blocking(catalog::open_catalog).await {
                Ok(Ok((context, workspaces, active_workspace))) => {
                    self.context.set(Some(context));
                    self.workspaces.set(workspaces);
                    if let Some(id) = active_workspace {
                        self.select_workspace(&id);
                    } else {
                        self.status.set("Add a repository to get started".into());
                    }
                }
                Ok(Err(error)) => self.error(error),
                Err(error) => self.error(error),
            }
        });
    }

    fn add_repository(self) {
        if self.adding_repository.get_untracked() {
            return;
        }
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        let request = self.repository_request.get_untracked();
        let workspace = self
            .active_workspace
            .get_untracked()
            .map(|id| id.to_string());
        self.adding_repository.set(true);
        spawn(async move {
            let paths = pick_paths(OpenDialog::folders()).await;
            let path = match paths {
                Ok(paths) => paths.and_then(|paths| paths.into_iter().next()),
                Err(error) => {
                    if request == self.repository_request.get_untracked() {
                        self.error(error);
                    }
                    None
                }
            };
            if let Some(path) = path {
                if request == self.repository_request.get_untracked() {
                    self.status.set("Adding repository…".into());
                }
                match blocking(move || catalog::add_repository(&context, workspace, path)).await {
                    Ok(Ok((mut workspace, repository))) => {
                        let id = workspace.id.clone();
                        self.workspaces.update(|workspaces| {
                            if let Some(existing) = workspaces.iter_mut().find(|item| item.id == id)
                            {
                                workspace
                                    .last_active_repo_id
                                    .clone_from(&existing.last_active_repo_id);
                                *existing = workspace;
                            } else {
                                workspaces.push(workspace);
                            }
                        });
                        if request == self.repository_request.get_untracked() {
                            if let Some(repository) = repository {
                                self.set_active_workspace(&id);
                                self.select_repository(&repository);
                            } else {
                                self.status.set("Repository already added".into());
                            }
                        }
                    }
                    Ok(Err(error)) if request == self.repository_request.get_untracked() => {
                        self.error(error)
                    }
                    Err(error) if request == self.repository_request.get_untracked() => {
                        self.error(error)
                    }
                    Ok(Err(_)) | Err(_) => {}
                }
            }
            self.adding_repository.set(false);
        });
    }

    fn open_new_workspace(self) {
        self.new_workspace_name.set(String::new());
        self.new_workspace_open.set(true);
    }

    fn create_workspace(self) {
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
        spawn(async move {
            let result = blocking(move || create_workspace(&context, name)).await;
            self.creating_workspace.set(false);
            match result {
                Ok(Ok(workspace)) => {
                    let id = workspace.id.clone();
                    self.workspaces
                        .update(|workspaces| workspaces.push(workspace));
                    self.new_workspace_open.set(false);
                    self.select_workspace(&id);
                }
                Ok(Err(error)) => self.error(error),
                Err(error) => self.error(error),
            }
        });
    }

    fn select_workspace(self, id: &str) {
        let repository = self.workspaces.with_untracked(|workspaces| {
            let workspace = workspaces.iter().find(|workspace| workspace.id == id)?;
            workspace
                .repos
                .iter()
                .find(|repo| Some(repo.id.as_str()) == workspace.last_active_repo_id.as_deref())
                .or_else(|| workspace.repos.first())
                .cloned()
        });
        self.set_active_workspace(id);
        self.load_repository(repository, false);
    }

    fn set_active_workspace(self, id: &str) {
        if self
            .active_workspace
            .with_untracked(|active| active.as_deref() == Some(id))
        {
            return;
        }
        self.active_workspace.set(Some(id.to_owned().into()));
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        let selection = self.selection_for(None);
        let request = selection
            .latest
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let id = id.to_owned();
        spawn(async move {
            let pending = selection.clone();
            let result = blocking(move || {
                let _write = pending
                    .write
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if pending.latest.load(Ordering::Acquire) == request {
                    catalog::save_active_workspace(&context, &id)?;
                }
                Ok::<_, gitwave_core::domain::error::AppError>(())
            })
            .await;
            if selection.latest.load(Ordering::Acquire) == request {
                match result {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => self.error(error),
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
                .flat_map(|workspace| &workspace.repos)
                .find(|repo| repo.id == id)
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
        self.active_repository.set(repository.clone());
        self.branches.set(Vec::new());
        self.commits.set(Vec::new());
        self.history_cursor.set(None);
        self.loading_more.set(false);
        next_request(self.commit_request);
        self.selected_commit.set(None);
        self.details.set(None);
        self.clear_file();

        let Some(repository) = repository else {
            self.status.set("No repository selected".into());
            return;
        };
        self.status.set("Loading repository…".into());
        let context = self.context.get_untracked();
        spawn(async move {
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
                    let head = page.commits.first().map(|commit| commit.sha.clone());
                    self.branches.set(branches);
                    self.commits.set(page.commits);
                    self.history_cursor.set(page.next_cursor);
                    self.status.set("Ready".into());
                    if let Some(sha) = head {
                        self.select_commit(sha);
                    }
                }
                Ok(Err(error)) => self.error(error),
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
        spawn(async move {
            let result = blocking(move || catalog::load_repository(&path)).await;
            if request != self.repository_request.get_untracked() {
                return;
            }
            match result {
                Ok(Ok((page, branches))) => {
                    let head = page.commits.first().map(|commit| commit.sha.clone());
                    self.branches.set(branches);
                    self.commits.set(page.commits);
                    self.history_cursor.set(page.next_cursor);
                    if self.selected_commit.with_untracked(Option::is_none)
                        && let Some(sha) = head
                    {
                        self.select_commit(sha);
                    }
                }
                Ok(Err(error)) => self.error(error),
                Err(error) => self.error(error),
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
        spawn(async move {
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
                Ok(Err(error)) => self.error(error),
                Err(error) => self.error(error),
            }
        });
    }

    fn select_commit(self, sha: String) {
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
        spawn(async move {
            let result = blocking(move || catalog::load_commit(&path, &sha)).await;
            if request != self.commit_request.get_untracked() {
                return;
            }
            match result {
                Ok(Ok(details)) => {
                    let items = history_view::files_tree(&details.files);
                    let first = history_view::first_file(&items);
                    self.file_items.set(items);
                    self.details.set(Some(details));
                    if let Some(file) = first {
                        self.expanded_files.set(
                            file.match_indices('/')
                                .map(|(index, _)| SharedString::from(file[..=index].to_owned()))
                                .collect(),
                        );
                        self.select_file(&file);
                    }
                }
                Ok(Err(error)) => self.error(error),
                Err(error) => self.error(error),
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
        if !self.details.with_untracked(|details| {
            details
                .as_ref()
                .is_some_and(|commit| commit.files.iter().any(|item| item.path == file.as_ref()))
        }) {
            return;
        }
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
        let file = file.to_string();
        spawn(async move {
            let result = blocking(move || catalog::load_diff(&path, &sha, &file)).await;
            if request != self.file_request.get_untracked() {
                return;
            }
            match result {
                Ok(Ok(preview)) => self.diff.set(Some(preview)),
                Ok(Err(error)) => self.error(error),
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

fn next_request(epoch: Signal<u64>) -> u64 {
    let request = epoch.get_untracked().wrapping_add(1);
    epoch.set(request);
    request
}

pub(crate) fn workbench() -> impl IntoElement {
    let state = Workbench::new();
    let show_changes = signal(false);
    let changes = changes::Changes::new(
        state.active_repository,
        state.status,
        show_changes,
        state.git_busy,
    );
    effect(move || {
        let repository = state.active_repository.get();
        if show_changes.get() {
            changes.refresh(repository, true);
        } else {
            changes.hide();
        }
    });
    spawn(async move {
        loop {
            timer(std::time::Duration::from_secs(2)).await;
            if show_changes.get_untracked() {
                changes.refresh(state.active_repository.get_untracked(), false);
            }
        }
    });
    state.open_catalog();
    let sync = crate::sync::Sync::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
    );

    let stashes = crate::stashes::Stashes::new(
        state.context,
        state.active_repository,
        state.git_busy,
        state.status,
    );
    let refresh = move || {
        state.refresh_history();
        changes.refresh(state.active_repository.get_untracked(), true);
    };

    view()
        .flex_1()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .child(
                    button()
                        .disabled(move || {
                            state.context.with(Option::is_none) || state.adding_repository.get()
                        })
                        .child(text("Add Repository"))
                        .on_press(move || state.add_repository()),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .items_center()
                        .child(stashes.controls(refresh))
                        .child(sync.controls(refresh)),
                ),
        )
        .child(
            view().flex_1().min_h(px(0.0)).child(
                h_resizable()
                    .handle_class("bg-border")
                    .child(
                        resizable_panel()
                            .size(px(260.0))
                            .min_size(px(170.0))
                            .fixed(true)
                            .child(sidebar(state, show_changes, changes)),
                    )
                    .child(resizable_panel().child(dynamic(move || {
                        if show_changes.get() {
                            changes::panel(changes, move || state.refresh_history()).into_element()
                        } else {
                            history(state).into_element()
                        }
                    }))),
            ),
        )
        .child(view().px_3().py_2().child(text(state.status)))
        .child(dynamic(move || {
            state
                .new_workspace_open
                .get()
                .then(|| new_workspace_dialog(state))
        }))
}

fn new_workspace_dialog(state: Workbench) -> impl IntoElement {
    dialog()
        .label("New Workspace")
        .on_cancel(move || {
            if !state.creating_workspace.get_untracked() {
                state.new_workspace_open.set(false);
            }
        })
        .child(
            view()
                .gap_3()
                .p_4()
                .child(text("New Workspace"))
                .child(
                    input()
                        .label("Workspace name")
                        .placeholder("Workspace name")
                        .value(state.new_workspace_name)
                        .on_change(move |name: &str| state.new_workspace_name.set(name.to_owned()))
                        .on_submit(move |_: &str| state.create_workspace()),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(
                            button()
                                .child(text("Cancel"))
                                .disabled(state.creating_workspace)
                                .on_press(move || state.new_workspace_open.set(false)),
                        )
                        .child(
                            button()
                                .child(text("Create"))
                                .disabled(move || {
                                    state.creating_workspace.get()
                                        || state
                                            .new_workspace_name
                                            .with(|name| name.trim().is_empty())
                                })
                                .on_press(move || state.create_workspace()),
                        ),
                ),
        )
}

fn sidebar(
    state: Workbench,
    show_changes: Signal<bool>,
    changes: changes::Changes,
) -> impl IntoElement {
    view()
        .flex_1()
        .gap_2()
        .p_2()
        .child(
            select()
                .placeholder("Workspace")
                .items(move || {
                    state.workspaces.with(|workspaces| {
                        workspaces
                            .iter()
                            .map(|workspace| {
                                SelectItem::new(workspace.id.clone(), workspace.name.clone())
                            })
                            .chain(std::iter::once(SelectItem::new(
                                NEW_WORKSPACE,
                                "New Workspace…",
                            )))
                            .collect::<Vec<_>>()
                    })
                })
                .disabled(move || {
                    state.context.with(Option::is_none) || state.creating_workspace.get()
                })
                .value(move || SelectValue::from(state.active_workspace.get()))
                .on_change(move |id: &Option<SharedString>| {
                    if let Some(id) = id {
                        if id.as_ref() == NEW_WORKSPACE {
                            state.open_new_workspace();
                        } else {
                            state.select_workspace(id.as_ref());
                        }
                    }
                }),
        )
        .child(text("Repositories"))
        .child(
            tree()
                .accessibility_label("Repositories")
                .items(move || {
                    state.workspaces.with(|workspaces| {
                        let active = state.active_workspace.get();
                        workspaces
                            .iter()
                            .find(|workspace| Some(workspace.id.as_str()) == active.as_deref())
                            .into_iter()
                            .flat_map(|workspace| &workspace.repos)
                            .map(|repo| TreeItem::new(repo.id.clone(), repository_name(repo)))
                            .collect::<Vec<_>>()
                    })
                })
                .selected(move || {
                    SelectValue::from(state.active_repository.with(|repo| {
                        repo.as_ref()
                            .map(|repo| SharedString::from(repo.id.clone()))
                    }))
                })
                .on_selected_change(move |id: &SharedString| state.select_repository(id.as_ref()))
                .flex_1(),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(
                    button()
                        .child(text("History"))
                        .on_press(move || show_changes.set(false)),
                )
                .child(
                    button()
                        .child(text("Changes"))
                        .on_press(move || show_changes.set(true)),
                ),
        )
        .child(branches::panel(
            branches::BranchInputs {
                context: state.context,
                entries: state.branches,
                repo: state.active_repository,
                selected_commit: state.selected_commit,
                notice: state.status,
                busy: state.git_busy,
            },
            move |sha| {
                show_changes.set(false);
                state.select_commit(sha);
            },
            move || {
                let repository = state.active_repository.get_untracked();
                state.refresh_history();
                changes.refresh(repository, true);
            },
        ))
}

fn history(state: Workbench) -> impl IntoElement {
    let row_art = computed(move || state.commits.with(|commits| route(commits)));
    let width = computed(move || {
        state
            .commits
            .with(|commits| history_view::graph_width(commits))
    });
    let list = virtual_list(
        move || state.commits.with(Vec::len),
        move |row| {
            button()
                .w_full()
                .child(
                    canvas(move || {
                        let index = row.index();
                        state.commits.with(|commits| {
                            row_art.with(|art| {
                                commits
                                    .get(index)
                                    .zip(art.get(index))
                                    .map(|(commit, row)| history_view::graph_row(commit, row))
                                    .unwrap_or_default()
                            })
                        })
                    })
                    .w(move || px(width.get()))
                    .h(px(history_view::HISTORY_ROW_HEIGHT))
                    .flex_none(),
                )
                .child(text(move || {
                    state.commits.with(|commits| {
                        commits
                            .get(row.index())
                            .map(|commit| {
                                format!(
                                    "{}   {}   {}",
                                    short_sha(&commit.sha),
                                    commit.message_summary,
                                    commit.author
                                )
                            })
                            .unwrap_or_default()
                    })
                }))
                .on_press(move || {
                    if let Some(sha) = state.commits.with_untracked(|commits| {
                        commits.get(row.index()).map(|commit| commit.sha.clone())
                    }) {
                        state.select_commit(sha);
                    }
                })
        },
    )
    .estimated_item_size(px(30.0))
    .flex_1();

    v_resizable()
        .handle_class("bg-border")
        .child(
            resizable_panel().size(px(320.0)).child(
                view()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(view().px_3().py_2().child(text("History")))
                    .child(list)
                    .child(dynamic(move || {
                        state.history_cursor.with(Option::is_some).then(|| {
                            button()
                                .disabled(state.loading_more)
                                .child(text("Load more commits"))
                                .on_press(move || state.load_more())
                        })
                    })),
            ),
        )
        .child(resizable_panel().child(inspector(state)))
}

fn inspector(state: Workbench) -> impl IntoElement {
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            view().px_3().py_2().child(
                text(move || {
                    state.details.with(|details| {
                        details
                            .as_ref()
                            .map(|details| details.message_full.clone())
                            .unwrap_or_default()
                    })
                })
                .select_text(),
            ),
        )
        .child(
            view().flex_1().min_h(px(0.0)).child(
                h_resizable()
                    .handle_class("bg-border")
                    .child(
                        resizable_panel().size(px(260.0)).min_size(px(150.0)).child(
                            tree()
                                .accessibility_label("Changed files")
                                .items(state.file_items)
                                .expanded(move || Some(state.expanded_files.get()))
                                .on_expanded_change(move |paths: &Vec<SharedString>| {
                                    state.expanded_files.set(paths.clone())
                                })
                                .selected(move || {
                                    SelectValue::from(state.file_tree_selection.get())
                                })
                                .on_selected_change(move |file: &SharedString| {
                                    state.select_file(file)
                                })
                                .flex_1(),
                        ),
                    )
                    .child(
                        resizable_panel().child(
                            view()
                                .flex_1()
                                .min_h(px(0.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .px_3()
                                        .py_2()
                                        .child(text(move || {
                                            state
                                                .selected_file
                                                .get()
                                                .unwrap_or_else(|| "Diff".into())
                                        }))
                                        .child(
                                            button()
                                                .child(text(move || {
                                                    if state.split.get() {
                                                        "Unified"
                                                    } else {
                                                        "Side by side"
                                                    }
                                                }))
                                                .on_press(move || {
                                                    state.split.update(|split| *split = !*split)
                                                }),
                                        ),
                                )
                                .child(dynamic(move || {
                                    state
                                        .diff
                                        .with(|diff| {
                                            diff.as_ref().is_some_and(|preview| preview.truncated)
                                        })
                                        .then(|| text("Diff preview truncated"))
                                }))
                                .child(history_view::diff_panel(
                                    state.selected_file,
                                    state.diff,
                                    state.split,
                                )),
                        ),
                    ),
            ),
        )
}

fn repository_name(repository: &RepoRef) -> String {
    repository.nickname.clone().unwrap_or_else(|| {
        Path::new(&repository.path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&repository.path)
            .to_owned()
    })
}

fn short_sha(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}
