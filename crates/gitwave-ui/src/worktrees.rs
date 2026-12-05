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
        error_codes::git::{WORKTREE_PATH_REQUIRED, WORKTREE_TARGET_CHANGED},
        workspace::RepoRef,
        worktree::WorktreeInfo,
    },
};
use nsh_base::{SelectItem, SelectValue};
use nsh_core::{element::pick_paths, file_dialog::OpenDialog, prelude::*, t};

use crate::chrome::{self, glyph};

#[derive(Clone, Copy)]
pub(crate) struct Worktrees {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repo: Signal<Option<RepoRef>>,
    busy: Signal<bool>,
    notice: Signal<SharedString>,
    target: Signal<Option<RepoRef>>,
    expanded: Signal<bool>,
    request: Signal<u64>,
    entries: Signal<Vec<WorktreeInfo>>,
    confirm_remove: Signal<Option<(RepoRef, WorktreeInfo)>>,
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
                            WORKTREE_PATH_REQUIRED,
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
                        WORKTREE_TARGET_CHANGED,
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
            expanded: signal(false),
            request: signal(0),
            entries: signal(Vec::new()),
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
            state.expanded.set(false);
            state
                .request
                .update(|request| *request = request.wrapping_add(1));
            state.entries.set(Vec::new());
            state.confirm_remove.set(None);
            state.error.set(None);
        });
        state
    }

    pub(crate) fn sidebar(
        self,
        on_change: impl Fn() + Clone + 'static,
        on_activate: impl Fn(RepoRef) + Copy + 'static,
    ) -> impl IntoElement {
        view()
            .child(
                chrome::resource_disclosure(self.expanded, chrome::glyph::FOLDER, || {
                    t!("repo.worktrees.title")
                })
                .disabled(move || self.busy.get() || self.repo.with(Option::is_none))
                .on_press(move || {
                    self.expanded.update(|expanded| *expanded = !*expanded);
                    if self.expanded.get_untracked() {
                        self.refresh();
                    }
                }),
            )
            .child(dynamic(move || {
                let target = self.repo.get()?;
                self.expanded.get().then(|| {
                    view()
                        .gap_1()
                        .child(
                            self.error
                                .get()
                                .filter(|_| self.target.with(Option::is_none))
                                .map(crate::ui::dialog_error),
                        )
                        .child(
                            self.entries.with(Vec::is_empty).then(|| {
                                crate::chrome::empty_resource(|| t!("repo.worktrees.empty"))
                            }),
                        )
                        .children(
                            self.entries
                                .get()
                                .into_iter()
                                .map(|entry| self.row(target.clone(), entry, on_activate)),
                        )
                })
            }))
            .child(dynamic(move || {
                self.confirm_remove.get().map(|(_, entry)| {
                    let complete = on_change.clone();
                    let label = || t!("repo.worktrees.removeTitle");
                    let close = move || self.confirm_remove.set(None);
                    crate::ui::dialog()
                        .label(label)
                        .on_cancel(close)
                        .child(crate::ui::dialog_body(
                            view()
                                .p_4()
                                .gap_3()
                                .child(crate::ui::dialog_heading(label, close))
                                .child(text(t!("repo.worktrees.removeConfirm", path = entry.path)))
                                .child(
                                    crate::ui::dialog_actions()
                                        .child(
                                            crate::ui::dialog_secondary()
                                                .child(text(|| t!("common.cancel")))
                                                .disabled(self.busy)
                                                .on_press(close),
                                        )
                                        .child(
                                            crate::ui::dialog_danger()
                                                .child(text(label))
                                                .disabled(self.busy)
                                                .on_press(move || self.remove(complete.clone())),
                                        ),
                                ),
                            460.0,
                        ))
                })
            }))
    }

    fn row(
        self,
        target: RepoRef,
        entry: WorktreeInfo,
        on_activate: impl Fn(RepoRef) + Copy + 'static,
    ) -> impl IntoElement {
        let heading = match &entry.branch {
            Some(branch) if !branch.is_empty() => format!("{} · {branch}", entry.name),
            _ => entry.name.clone(),
        };
        let switch = entry.clone();
        let switch_target = target.clone();
        let is_main = entry.is_main;
        let path = entry.path.clone();
        view()
            .min_w(px(0.0))
            .flex_row()
            .items_center()
            .gap_1()
            .app_class("px-2 py-1")
            .child(chrome::icon(glyph::FOLDER, 12.0))
            .child(
                view()
                    .min_w(px(0.0))
                    .flex_1()
                    .child(text(heading).truncate().app_class("text-[12px]"))
                    .child(
                        text(path)
                            .truncate()
                            .app_class("text-[10px] text-workbench-muted"),
                    ),
            )
            .child(is_main.then(|| {
                text(|| t!("repo.worktrees.main"))
                    .app_class("shrink-0 text-[10px] text-accent-text")
            }))
            .child((!is_main).then(|| {
                view()
                    .flex_row()
                    .gap_1()
                    .child(
                        chrome::panel_action()
                            .child(chrome::icon(glyph::OPEN_FOLDER, 12.0))
                            .accessibility_label(|| Some(t!("repo.worktrees.switchTitle").into()))
                            .disabled(self.busy)
                            .on_press(move || {
                                if self.is_current(&switch_target) {
                                    self.activate(switch.clone(), on_activate);
                                }
                            }),
                    )
                    .child(
                        chrome::panel_action()
                            .child(chrome::icon(glyph::CLOSE, 12.0).app_class("text-destructive"))
                            .accessibility_label(|| Some(t!("repo.worktrees.removeTitle").into()))
                            .disabled(self.busy)
                            .on_press(move || {
                                if self.is_current(&target) {
                                    self.confirm_remove
                                        .set(Some((target.clone(), entry.clone())));
                                }
                            }),
                    )
            }))
    }

    pub(crate) fn dialog(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        dynamic(move || {
            self.target
                .with(Option::is_some)
                .then(|| self.editor(on_change.clone()))
        })
    }

    pub(crate) fn open(self, new_branch: bool) {
        let Some(repo) = self.repo.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || self.browsing.get_untracked() {
            return;
        }
        self.branch.set(String::new());
        self.path.set(String::new());
        self.picked_parent.set(None);
        self.start.set(String::new());
        self.new_branch.set(new_branch);
        self.error.set(None);
        self.target.set(Some(repo));
    }

    fn editor(self, on_change: impl Fn() + Clone + 'static) -> impl IntoElement {
        let close = move || self.close();
        let title = || t!("commits.worktree.createTitle");
        crate::ui::dialog().label(title).on_cancel(close).child(
            crate::ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading(title, close))
                    .child(dynamic(move || {
                        self.new_branch.get().then(|| {
                            crate::ui::dialog_description(|| {
                                t!("commits.worktree.createDescription")
                            })
                        })
                    }))
                    .child(
                        view()
                            .gap_2()
                            .app_class("rounded-xl bg-background p-3")
                            .child(
                                view()
                                    .gap_1()
                                    .child(crate::ui::dialog_label(|| {
                                        t!("repo.worktrees.branchSource")
                                    }))
                                    .child(self.branch_source()),
                            )
                            .child(dynamic(move || {
                                self.new_branch.get().then(|| {
                                    view()
                                        .gap_1()
                                        .child(crate::ui::dialog_label(|| {
                                            t!("commits.worktree.startFrom")
                                        }))
                                        .child(
                                            crate::ui::dialog_input()
                                                .label(|| t!("commits.worktree.startFrom"))
                                                .placeholder(|| {
                                                    t!("repo.worktrees.startPlaceholder")
                                                })
                                                .value(self.start)
                                                .readonly(self.busy)
                                                .on_change(move |value: &str| {
                                                    self.start.set(value.to_owned())
                                                }),
                                        )
                                })
                            }))
                            .child(
                                view()
                                    .gap_1()
                                    .child(crate::ui::dialog_label(|| {
                                        t!("commits.worktree.branchName")
                                    }))
                                    .child(
                                        crate::ui::focused_dialog_input(close)
                                            .label(|| t!("commits.worktree.branchName"))
                                            .placeholder(|| {
                                                t!("commits.worktree.branchNamePlaceholder")
                                            })
                                            .value(self.branch)
                                            .readonly(self.busy)
                                            .on_change(move |value: &str| {
                                                self.branch.set(value.to_owned())
                                            }),
                                    ),
                            )
                            .child(
                                view()
                                    .gap_1()
                                    .child(crate::ui::dialog_label(|| t!("commits.repo.location")))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                crate::ui::dialog_input()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .label(|| t!("commits.repo.location"))
                                                    .placeholder(|| {
                                                        t!("commits.worktree.locationPlaceholder")
                                                    })
                                                    .value(move || self.path_value())
                                                    .readonly(move || {
                                                        self.busy.get() || self.browsing.get()
                                                    })
                                                    .on_change(move |value: &str| {
                                                        self.picked_parent.set(None);
                                                        self.path.set(value.to_owned());
                                                    }),
                                            )
                                            .child(
                                                chrome::title_action()
                                                    .size(px(30.0))
                                                    .px_0()
                                                    .justify_center()
                                                    .accessibility_label(|| {
                                                        Some(t!("common.browse").into())
                                                    })
                                                    .tooltip(chrome::tooltip_label(|| {
                                                        t!("common.browse")
                                                    }))
                                                    .child(chrome::icon(glyph::OPEN_FOLDER, 14.0))
                                                    .disabled(move || {
                                                        self.busy.get() || self.browsing.get()
                                                    })
                                                    .on_press(move || self.browse()),
                                            ),
                                    ),
                            ),
                    )
                    .child(dynamic(move || {
                        self.error.get().map(crate::ui::dialog_error)
                    }))
                    .child(crate::ui::dialog_form_actions(
                        crate::ui::dialog_cancel()
                            .w(relative(0.3))
                            .disabled(move || self.busy.get() || self.browsing.get())
                            .on_press(close),
                        crate::ui::dialog_primary()
                            .child(text(|| t!("commits.action.create")))
                            .disabled(move || {
                                self.busy.get()
                                    || self.browsing.get()
                                    || !Path::new(&self.worktree_path()).is_absolute()
                                    || self.branch.with(|branch| branch.trim().is_empty())
                            })
                            .on_press(move || self.create(on_change.clone())),
                    )),
                480.0,
                false,
                close,
            ),
        )
    }

    fn branch_source(self) -> impl IntoElement {
        crate::ui::dialog_select(
            || t!("repo.worktrees.branchSource"),
            move || {
                Some(if self.new_branch.get() {
                    t!("repo.worktrees.newBranch").into()
                } else {
                    t!("repo.worktrees.existingBranch").into()
                })
            },
        )
        .items(|| {
            vec![
                SelectItem::new("existing", t!("repo.worktrees.existingBranch")),
                SelectItem::new("new", t!("repo.worktrees.newBranch")),
            ]
        })
        .value(move || {
            SelectValue::from(Some(SharedString::from(if self.new_branch.get() {
                "new"
            } else {
                "existing"
            })))
        })
        .disabled(self.busy)
        .on_change(move |value: &Option<SharedString>| {
            self.new_branch.set(value.as_deref() == Some("new"))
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
                Write::Add {
                    path,
                    branch,
                    start: (!start.is_empty()).then_some(start),
                    new_branch: self.new_branch.get_untracked(),
                },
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

    fn activate(self, selected: WorktreeInfo, on_activate: impl Fn(RepoRef) + 'static) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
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
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn remove(self, on_change: impl Fn() + 'static) {
        let Some((target, entry)) = self.confirm_remove.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || entry.is_main || !self.is_current(&target) {
            return;
        }
        self.confirm_remove.set(None);
        self.run(Write::Remove(entry), on_change);
    }

    fn run(self, write: Write, on_change: impl Fn() + 'static) {
        let creating = matches!(&write, Write::Add { .. });
        let target = if creating { self.target } else { self.repo };
        let Some((repo, context)) = target.get_untracked().zip(self.context.get_untracked()) else {
            return;
        };
        if self.busy.get_untracked() || !self.is_current(&repo) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || write.run(&context, &target)).await;
            self.busy.set(false);
            if !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok(message)) => {
                    self.notice.set(message.into());
                    if creating {
                        self.close();
                    }
                    if self.expanded.get_untracked() {
                        self.refresh();
                    }
                    on_change();
                }
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn refresh(self) {
        let Some((repo, context)) = self.repo.get_untracked().zip(self.context.get_untracked())
        else {
            return;
        };
        let request = self.request.get_untracked().wrapping_add(1);
        self.request.set(request);
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                list_worktrees_in_repo(&context, &target.workspace_id, &target.id)
            })
            .await;
            if self.request.get_untracked() != request || !self.is_current(&repo) {
                return;
            }
            match result {
                Ok(Ok(entries)) => self.entries.set(entries),
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn is_current(self, target: &RepoRef) -> bool {
        self.repo
            .with_untracked(|repo| repo.as_ref() == Some(target))
    }
}
