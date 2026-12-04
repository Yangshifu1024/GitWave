use std::path::Path;

use gitwave_core::{
    application::{
        AppContext,
        use_cases::{
            add_worktree_in_repo, list_worktrees_in_repo, register_worktree_in_repo,
            remove_worktree_in_repo,
        },
    },
    domain::{
        error::{AppError, Result},
        workspace::RepoRef,
        worktree::WorktreeInfo,
    },
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::{element::pick_paths, file_dialog::OpenDialog, prelude::*};

#[derive(Clone, Copy)]
pub(crate) struct Worktrees {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repo: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    target: Signal<Option<RepoRef>>,
    create_only: Signal<bool>,
    entries: Signal<Vec<WorktreeInfo>>,
    selected: Signal<Option<SharedString>>,
    confirm_remove: Signal<Option<WorktreeInfo>>,
    branch: Signal<String>,
    path: Signal<String>,
    picked_parent: Signal<Option<String>>,
    browsing: Signal<bool>,
    start: Signal<String>,
    new_branch: Signal<bool>,
    error: Signal<Option<SharedString>>,
}

enum Write {
    Add {
        path: String,
        branch: String,
        start: Option<String>,
        new_branch: bool,
    },
    Remove(WorktreeInfo),
}

impl Write {
    fn run(self, context: &AppContext, repo: &RepoRef) -> Result<String> {
        let workspace = &repo.workspace_id;
        let repo_id = &repo.id;
        match self {
            Self::Add {
                path,
                branch,
                start,
                new_branch,
            } => {
                let name = Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| {
                        AppError::protocol(
                            "git.invalid_worktree_name",
                            "Enter a local path with a directory name.",
                        )
                    })?
                    .to_owned();
                let tree = add_worktree_in_repo(
                    context, workspace, repo_id, name, path, branch, new_branch, start,
                )?;
                Ok(format!("Created worktree {}", tree.name))
            }
            Self::Remove(tree) => {
                let current = list_worktrees_in_repo(context, workspace, repo_id)?;
                if tree.is_main || !current.contains(&tree) {
                    return Err(AppError::version_conflict(
                        "git.worktree_target_changed",
                        "The worktree changed. Review the updated worktree list.",
                    ));
                }
                remove_worktree_in_repo(context, workspace, repo_id, tree.name.clone())?;
                Ok(format!("Removed worktree {}", tree.name))
            }
        }
    }
}

impl Worktrees {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repo: Signal<Option<RepoRef>>,
        busy: Signal<bool>,
        notice: Signal<SharedString>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            context,
            repo,
            busy,
            notice,
            target: signal(None),
            create_only: signal(false),
            entries: signal(Vec::new()),
            selected: signal(None),
            confirm_remove: signal(None),
            branch: signal(String::new()),
            path: signal(String::new()),
            picked_parent: signal(None),
            browsing: signal(false),
            start: signal(String::new()),
            new_branch: signal(false),
            error: signal(None),
        };
        effect(move || {
            let _ = repo.get();
            state.target.set(None);
        });
        state
    }

    pub(crate) fn button(self) -> impl IntoElement {
        crate::chrome::resource_button()
            .child(text(|| nsh_core::t!("repo.worktrees.title")))
            .disabled(move || self.busy.get() || self.repo.with(Option::is_none))
            .on_press(move || self.open(false))
    }

    pub(crate) fn dialog(
        self,
        on_change: impl Fn() + Clone + 'static,
        on_activate: impl Fn(RepoRef) + Copy + 'static,
    ) -> impl IntoElement {
        dynamic(move || {
            self.target
                .with(Option::is_some)
                .then(|| self.editor(on_change.clone(), on_activate))
        })
    }

    pub(crate) fn open(self, create_only: bool) {
        let Some(repo) = self.repo.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || self.browsing.get_untracked() {
            return;
        }
        self.entries.set(Vec::new());
        self.selected.set(None);
        self.confirm_remove.set(None);
        self.branch.set(String::new());
        self.path.set(String::new());
        self.picked_parent.set(None);
        self.start.set(String::new());
        self.new_branch.set(create_only);
        self.create_only.set(create_only);
        self.error.set(None);
        self.target.set(Some(repo));
        if !create_only {
            self.run(None, || {});
        }
    }

    fn editor(
        self,
        on_change: impl Fn() + Clone + 'static,
        on_activate: impl Fn(RepoRef) + Copy + 'static,
    ) -> impl IntoElement {
        let after_create = on_change.clone();
        let title = move || {
            if self.create_only.get() {
                nsh_core::t!("menu.repository.worktreeNew.text")
            } else {
                nsh_core::t!("repo.worktrees.title")
            }
        };
        crate::ui::dialog()
            .label(title)
            .on_cancel(move || self.close())
            .child(crate::ui::dialog_body(
                view()
                    .gap_3()
                    .p_4()
                    .child(crate::ui::dialog_heading(title, move || self.close()))
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(dynamic(move || {
                        (!self.create_only.get())
                            .then(|| self.management(on_change.clone(), on_activate))
                    }))
                    .child(
                        view()
                            .flex_row()
                            .items_end()
                            .gap_2()
                            .child(
                                crate::ui::dialog_input()
                                    .flex_1()
                                    .label(|| nsh_core::t!("repo.worktrees.path"))
                                    .placeholder(|| nsh_core::t!("repo.worktrees.pathPlaceholder"))
                                    .value(move || self.path_value())
                                    .readonly(move || self.busy.get() || self.browsing.get())
                                    .on_change(move |value: &str| {
                                        self.picked_parent.set(None);
                                        self.path.set(value.to_owned());
                                    }),
                            )
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.browse")))
                                    .disabled(move || self.busy.get() || self.browsing.get())
                                    .on_press(move || self.browse()),
                            ),
                    )
                    .child(
                        crate::ui::dialog_input()
                            .label(|| nsh_core::t!("branches.deleteDialog.branchLabel"))
                            .placeholder(|| nsh_core::t!("branches.deleteDialog.branchLabel"))
                            .value(self.branch)
                            .readonly(self.busy)
                            .on_change(move |value: &str| self.branch.set(value.to_owned())),
                    )
                    .child(dynamic(move || {
                        (!self.create_only.get()).then(|| {
                            crate::ui::dialog_select(
                                || nsh_core::t!("repo.worktrees.branchSource"),
                                move || {
                                    Some(if self.new_branch.get() {
                                        nsh_core::t!("repo.worktrees.newBranch").into()
                                    } else {
                                        nsh_core::t!("repo.worktrees.existingBranch").into()
                                    })
                                },
                            )
                            .items(|| {
                                vec![
                                    SelectItem::new(
                                        "existing",
                                        nsh_core::t!("repo.worktrees.existingBranch"),
                                    ),
                                    SelectItem::new(
                                        "new",
                                        nsh_core::t!("repo.worktrees.newBranch"),
                                    ),
                                ]
                            })
                            .value(move || {
                                SelectValue::from(Some(SharedString::from(
                                    if self.new_branch.get() {
                                        "new"
                                    } else {
                                        "existing"
                                    },
                                )))
                            })
                            .disabled(self.busy)
                            .on_change(
                                move |value: &Option<SharedString>| {
                                    self.new_branch.set(value.as_deref() == Some("new"))
                                },
                            )
                        })
                    }))
                    .child(dynamic(move || {
                        self.new_branch.get().then(|| {
                            crate::ui::dialog_input()
                                .label(|| nsh_core::t!("repo.worktrees.start"))
                                .placeholder(|| nsh_core::t!("repo.worktrees.startPlaceholder"))
                                .value(self.start)
                                .readonly(self.busy)
                                .on_change(move |value: &str| self.start.set(value.to_owned()))
                        })
                    }))
                    .child(
                        crate::ui::dialog_actions()
                            .child(
                                crate::ui::dialog_secondary()
                                    .child(text(|| nsh_core::t!("common.close")))
                                    .disabled(move || self.busy.get() || self.browsing.get())
                                    .on_press(move || self.close()),
                            )
                            .child(
                                crate::ui::dialog_primary()
                                    .child(text(|| {
                                        nsh_core::t!("menu.repository.worktreeNew.text")
                                    }))
                                    .disabled(move || {
                                        self.busy.get()
                                            || self.browsing.get()
                                            || !Path::new(&self.worktree_path()).is_absolute()
                                            || self.branch.with(|branch| branch.trim().is_empty())
                                    })
                                    .on_press(move || self.create(after_create.clone())),
                            ),
                    ),
                460.0,
            ))
    }

    fn management(
        self,
        on_change: impl Fn() + Clone + 'static,
        on_activate: impl Fn(RepoRef) + Copy + 'static,
    ) -> impl IntoElement {
        view()
            .gap_2()
            .child(
                crate::ui::dialog_select(
                    || nsh_core::t!("repo.worktrees.select"),
                    move || self.selection().map(|tree| tree.path.into()),
                )
                .items(move || {
                    self.entries.with(|entries| {
                        entries
                            .iter()
                            .map(|tree| {
                                let branch = tree.branch.as_deref().unwrap_or("detached HEAD");
                                SelectItem::new(
                                    tree.path.clone(),
                                    format!("{} · {branch}", tree.path),
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .value(move || SelectValue::from(self.selected.get()))
                .disabled(move || self.busy.get() || self.entries.with(Vec::is_empty))
                .on_change(move |value: &Option<SharedString>| {
                    self.confirm_remove.set(None);
                    self.selected.set(value.clone())
                }),
            )
            .child(
                crate::ui::dialog_secondary()
                    .child(text(|| nsh_core::t!("repo.worktrees.switch")))
                    .accessibility_label(|| Some(nsh_core::t!("repo.worktrees.switchTitle").into()))
                    .disabled(move || {
                        self.busy.get()
                            || self.browsing.get()
                            || self.selected.with(Option::is_none)
                    })
                    .on_press(move || self.activate(on_activate)),
            )
            .child(
                crate::ui::dialog_danger()
                    .child(text(|| nsh_core::t!("repo.worktrees.removeTitle")))
                    .disabled(move || {
                        self.busy.get() || self.selection().is_none_or(|tree| tree.is_main)
                    })
                    .on_press(move || self.confirm_remove.set(self.selection())),
            )
            .child(dynamic(move || {
                self.confirm_remove.get().map(|entry| {
                    let complete = on_change.clone();
                    crate::ui::confirm(
                        nsh_core::t!("repo.worktrees.removeConfirm", path = entry.path),
                        || nsh_core::t!("repo.worktrees.removeTitle"),
                        true,
                        move || self.remove(complete.clone()),
                        move || self.confirm_remove.set(None),
                    )
                })
            }))
    }

    fn selection(self) -> Option<WorktreeInfo> {
        let name = self.selected.get()?;
        self.entries.with(|entries| {
            entries
                .iter()
                .find(|tree| tree.path == name.as_ref())
                .cloned()
        })
    }

    fn close(self) {
        if !self.busy.get_untracked() && !self.browsing.get_untracked() {
            self.target.set(None);
        }
    }

    fn create(self, on_change: impl Fn() + 'static) {
        let path = untracked(|| self.worktree_path());
        let branch = self.branch.get_untracked().trim().to_owned();
        let start = self.start.get_untracked().trim().to_owned();
        if !self.busy.get_untracked()
            && !self.browsing.get_untracked()
            && Path::new(&path).is_absolute()
            && !branch.is_empty()
        {
            self.run(
                Some(Write::Add {
                    path,
                    branch,
                    start: (!start.is_empty()).then_some(start),
                    new_branch: self.new_branch.get_untracked(),
                }),
                on_change,
            );
        }
    }

    fn worktree_path(self) -> String {
        if self.picked_parent.with(Option::is_some) {
            self.path_value()
        } else {
            self.path.with(|path| path.trim().to_owned())
        }
    }

    fn path_value(self) -> String {
        let Some(parent) = self.picked_parent.get() else {
            return self.path.get();
        };
        let branch = self.branch.get();
        let Some(name) = Path::new(branch.trim()).file_name() else {
            return parent;
        };
        Path::new(&parent).join(name).to_string_lossy().into_owned()
    }

    fn browse(self) {
        let Some(target) = self.target.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || self.browsing.get_untracked() {
            return;
        }
        self.browsing.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = pick_paths(
                OpenDialog::folders().title(nsh_core::t!("repo.worktrees.chooseParent")),
            )
            .await;
            self.browsing.set(false);
            if !self.is_current(&target) {
                return;
            }
            match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.first().and_then(|path| path.to_str()) {
                        self.picked_parent.set(Some(path.to_owned()));
                        self.error.set(None);
                    } else {
                        self.error
                            .set(Some(nsh_core::t!("repo.worktrees.invalidPath").into()));
                    }
                }
                Ok(None) => {}
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn activate(self, on_activate: impl Fn(RepoRef) + 'static) {
        let Some(((repo, context), selected)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
            .zip(untracked(|| self.selection()))
        else {
            return;
        };
        if self.busy.get_untracked() || self.browsing.get_untracked() || !self.is_current(&repo) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                register_worktree_in_repo(&context, &target.workspace_id, &target.id, &selected)
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok(registered)) => {
                    self.close();
                    on_activate(registered);
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn remove(self, on_change: impl Fn() + 'static) {
        let Some(entry) = self.confirm_remove.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || entry.is_main {
            return;
        }
        self.confirm_remove.set(None);
        self.run(Some(Write::Remove(entry)), on_change);
    }

    fn run(self, write: Option<Write>, on_change: impl Fn() + 'static) {
        let Some((repo, context)) = self
            .target
            .get_untracked()
            .zip(self.context.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&repo) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || -> Result<_> {
                let message = write
                    .map(|write| write.run(&context, &target))
                    .transpose()?;
                let entries = list_worktrees_in_repo(&context, &target.workspace_id, &target.id);
                Ok((message, entries))
            })
            .await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok((message, entries))) => {
                    if let Some(message) = message {
                        self.notice.set(message.into());
                        if self.create_only.get_untracked() {
                            self.close();
                            on_change();
                            return;
                        }
                        on_change();
                    }
                    match entries {
                        Ok(entries) => {
                            self.entries.set(entries);
                            self.selected.set(None);
                            self.confirm_remove.set(None);
                        }
                        Err(error) => self.error.set(Some(error.to_string().into())),
                    }
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.target
            .with_untracked(|repo| repo.as_ref() == Some(target))
            && self
                .repo
                .with_untracked(|repo| repo.as_ref() == Some(target))
    }
}
