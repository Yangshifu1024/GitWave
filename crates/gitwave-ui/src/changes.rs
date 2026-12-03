use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use gitwave_core::domain::{
    error::Result,
    working_copy::{FileChange, WorkingCopy},
    workspace::RepoRef,
};
use gitwave_core::infrastructure::git::{
    diff_preview::{self, DiffPreview},
    git2_adapter::open_local,
    working_copy::{self, CommitTarget},
};
use nsh_base::{
    SelectValue, TreeItem, alert_dialog, button, h_resizable, resizable_panel, tree, v_resizable,
};
use nsh_core::{element::input, prelude::*};

use crate::history_view;

#[derive(Clone, Copy)]
pub(crate) struct Changes {
    repository: Signal<Option<RepoRef>>,
    notice: Signal<SharedString>,
    visible: Signal<bool>,
    snapshot: Signal<Option<Snapshot>>,
    selected: Signal<Option<FileChange>>,
    file: Signal<Option<SharedString>>,
    preview: Signal<Option<DiffPreview>>,
    split: Signal<bool>,
    drafts: Signal<HashMap<String, String>>,
    writing: Signal<bool>,
    confirming: Signal<bool>,
    refreshing: Signal<bool>,
    loading_preview: Signal<bool>,
    read_request: Signal<u64>,
    diff_request: Signal<u64>,
}

impl Changes {
    pub(crate) fn new(
        repository: Signal<Option<RepoRef>>,
        notice: Signal<SharedString>,
        visible: Signal<bool>,
    ) -> Self {
        Self {
            repository,
            notice,
            visible,
            snapshot: signal(None),
            selected: signal(None),
            file: signal(None),
            preview: signal_with(None, SignalEquals::Never),
            split: signal(false),
            drafts: signal(HashMap::new()),
            writing: signal(false),
            confirming: signal(false),
            refreshing: signal(false),
            loading_preview: signal(false),
            read_request: signal(0),
            diff_request: signal(0),
        }
    }

    pub(crate) fn hide(self) {
        advance(self.read_request);
        advance(self.diff_request);
        self.refreshing.set(false);
        self.loading_preview.set(false);
    }

    pub(crate) fn refresh(self, repository: Option<RepoRef>, reset: bool) {
        if !self.visible.get_untracked()
            || (!reset && (self.refreshing.get_untracked() || self.writing.get_untracked()))
        {
            return;
        }
        let request = advance(self.read_request);
        if reset {
            self.snapshot.set(None);
            self.clear_selection();
        }
        let Some(repository) = repository else {
            self.refreshing.set(false);
            return;
        };
        self.refreshing.set(true);
        let repository_id = repository.id.clone();
        spawn(async move {
            let result = blocking(move || read_status(&repository)).await;
            if request != self.read_request.get_untracked() || !self.is_current(&repository_id) {
                return;
            }
            self.refreshing.set(false);
            match result {
                Ok(Ok(snapshot)) => {
                    if self
                        .snapshot
                        .with_untracked(|previous| previous.as_ref() == Some(&snapshot))
                    {
                        if !self.loading_preview.get_untracked()
                            && let Some(file) =
                                self.selected.get_untracked().filter(|file| !file.staged)
                        {
                            self.load_preview(file);
                        }
                        return;
                    }
                    let current = self.selected.get_untracked();
                    let files = &snapshot.status.files;
                    let next = current
                        .as_ref()
                        .and_then(|selected| {
                            files
                                .iter()
                                .find(|file| {
                                    file.path == selected.path && file.staged == selected.staged
                                })
                                .or_else(|| files.iter().find(|file| file.path == selected.path))
                        })
                        .or_else(|| files.first())
                        .cloned();
                    self.snapshot.set(Some(snapshot));
                    if let Some(file) = next {
                        self.select(file);
                    } else {
                        self.clear_selection();
                    }
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn is_current(self, id: &str) -> bool {
        self.repository
            .with_untracked(|selected| selected.as_ref().is_some_and(|repo| repo.id == id))
    }

    fn clear_selection(self) {
        advance(self.diff_request);
        self.loading_preview.set(false);
        self.selected.set(None);
        self.file.set(None);
        self.preview.set(None);
    }

    fn select(self, file: FileChange) {
        let changed = self
            .selected
            .with_untracked(|selected| selected.as_ref() != Some(&file));
        self.file.set(Some(file.path.clone().into()));
        self.selected.set(Some(file.clone()));
        if changed {
            self.preview.set(None);
        }
        self.load_preview(file);
    }

    fn load_preview(self, file: FileChange) {
        let Some(repository) = self.repository.get_untracked() else {
            return;
        };
        let request = advance(self.diff_request);
        self.loading_preview.set(true);
        let repository_id = repository.id.clone();
        spawn(async move {
            let result = blocking(move || read_diff(&repository, &file)).await;
            if request != self.diff_request.get_untracked() || !self.is_current(&repository_id) {
                return;
            }
            self.loading_preview.set(false);
            match result {
                Ok(Ok(preview)) => self.preview.set(Some(preview)),
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn select_path(self, staged: bool, path: &str) {
        let file = self.snapshot.with_untracked(|snapshot| {
            snapshot
                .as_ref()?
                .status
                .files
                .iter()
                .find(|file| file.staged == staged && file.path == path)
                .cloned()
        });
        if let Some(file) = file {
            self.select(file);
        }
    }

    fn draft(self) -> String {
        self.repository.with(|repository| {
            self.drafts.with(|drafts| {
                repository
                    .as_ref()
                    .and_then(|repo| drafts.get(&repo.id))
                    .cloned()
                    .unwrap_or_default()
            })
        })
    }

    fn set_draft(self, draft: &str) {
        if let Some(repository) = self.repository.get_untracked() {
            self.drafts.update(|drafts| {
                drafts.insert(repository.id, draft.to_owned());
            });
        }
    }

    fn busy(self) -> bool {
        self.writing.get() || self.confirming.get() || self.repository.with(Option::is_none)
    }

    fn paths(self, staged: bool, all: bool) -> Vec<String> {
        self.snapshot.with_untracked(|snapshot| {
            let Some(snapshot) = snapshot else {
                return Vec::new();
            };
            let selection = self.selected.get_untracked();
            let mut seen = HashSet::new();
            snapshot
                .status
                .files
                .iter()
                .filter(|file| file.staged == staged && (all || selection.as_ref() == Some(*file)))
                .flat_map(|file| {
                    std::iter::once(file.path.as_str()).chain(file.old_path.as_deref())
                })
                .filter(|path| seen.insert(*path))
                .map(str::to_owned)
                .collect()
        })
    }

    fn edit_index(self, staged: bool, all: bool) {
        let paths = self.paths(staged, all);
        if !paths.is_empty() {
            self.apply(
                if staged {
                    Write::Unstage(paths)
                } else {
                    Write::Stage(paths)
                },
                || {},
            );
        }
    }

    fn discard_selected(self) {
        if self.confirming.get_untracked() || self.writing.get_untracked() {
            return;
        }
        let Some((repository, file)) = self
            .repository
            .get_untracked()
            .zip(self.selected.get_untracked())
        else {
            return;
        };
        if file.staged {
            return;
        }
        let paths = self.paths(false, false);
        if paths.is_empty() {
            return;
        }
        self.confirming.set(true);
        let answer = alert_dialog()
            .title("Discard Changes?")
            .description(format!(
                "Discard the unstaged changes to {}? This cannot be undone.",
                file.path
            ))
            .cancel("cancel", "Cancel")
            .destructive("discard", "Discard")
            .close_on_escape(true)
            .show();
        spawn(async move {
            let result = answer.await;
            self.confirming.set(false);
            if !self.visible.get_untracked() || !self.is_current(&repository.id) {
                return;
            }
            match result {
                Ok(answer) if answer.action.as_deref() == Some("discard") => {
                    self.apply(Write::Discard(paths), || {})
                }
                Ok(_) => {}
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn apply(self, action: Write, on_commit: impl Fn() + Clone + 'static) {
        let Some(repository) = self.repository.get_untracked() else {
            return;
        };
        let id = repository.id.clone();
        if self.writing.get_untracked()
            || !self.snapshot.with_untracked(|snapshot| {
                snapshot
                    .as_ref()
                    .is_some_and(|status| status.status.repo_id == id)
            })
        {
            return;
        }
        if let Write::Commit { message, .. } = &action
            && !has_message(message)
        {
            return;
        }
        advance(self.read_request);
        advance(self.diff_request);
        self.refreshing.set(false);
        self.loading_preview.set(false);
        self.writing.set(true);
        self.notice.set(action.progress().into());
        let success = action.success();
        let submitted_message = match &action {
            Write::Commit { message, .. } => Some(message.clone()),
            Write::Stage(_) | Write::Unstage(_) | Write::Discard(_) => None,
        };
        let target = repository.clone();
        spawn(async move {
            let result = blocking(move || write_repository(&target, action)).await;
            self.writing.set(false);
            if matches!(&result, Ok(Ok(Some(_))))
                && let Some(submitted) = submitted_message
            {
                self.drafts.update(|drafts| {
                    if drafts.get(&id) == Some(&submitted) {
                        drafts.remove(&id);
                    }
                });
            }
            if !self.is_current(&id) {
                return;
            }
            match result {
                Ok(Ok(Some(sha))) => {
                    on_commit();
                    self.notice
                        .set(format!("Created commit {}", sha.get(..7).unwrap_or(&sha)).into());
                }
                Ok(Ok(None)) => self.notice.set(success.into()),
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
            self.refresh(Some(repository), false);
        });
    }
}

enum Write {
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Discard(Vec<String>),
    Commit {
        message: String,
        expected: CommitTarget,
    },
}

impl Write {
    fn progress(&self) -> &'static str {
        match self {
            Self::Stage(_) => "Staging changes…",
            Self::Unstage(_) => "Unstaging changes…",
            Self::Discard(_) => "Discarding changes…",
            Self::Commit { .. } => "Creating commit…",
        }
    }

    fn success(&self) -> &'static str {
        match self {
            Self::Stage(_) | Self::Unstage(_) => "Index updated",
            Self::Discard(_) => "Changes discarded",
            Self::Commit { .. } => "Created commit",
        }
    }
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    status: WorkingCopy,
    target: CommitTarget,
}

fn read_status(repository: &RepoRef) -> Result<Snapshot> {
    let repo = open_local(Path::new(&repository.path))?;
    let status = working_copy::status(&repo, &repository.id)?;
    let target = working_copy::commit_target(&repo)?;
    Ok(Snapshot { status, target })
}

fn has_message(message: &str) -> bool {
    !message
        .trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
        .is_empty()
}

fn read_diff(repository: &RepoRef, file: &FileChange) -> Result<DiffPreview> {
    let repo = open_local(Path::new(&repository.path))?;
    diff_preview::preview(
        &repo,
        Some(&file.path),
        Some(file.staged),
        None,
        None,
        false,
    )
}

fn write_repository(repository: &RepoRef, write: Write) -> Result<Option<String>> {
    let repo = open_local(Path::new(&repository.path))?;
    match write {
        Write::Stage(paths) => working_copy::stage_paths(&repo, &paths).map(|()| None),
        Write::Unstage(paths) => working_copy::unstage_paths(&repo, &paths).map(|()| None),
        Write::Discard(paths) => {
            working_copy::discard_worktree_changes(&repo, &paths).map(|()| None)
        }
        Write::Commit { message, expected } => {
            working_copy::commit_at(&repo, &message, &expected).map(Some)
        }
    }
}

fn advance(epoch: Signal<u64>) -> u64 {
    let request = epoch.get_untracked().wrapping_add(1);
    epoch.set(request);
    request
}

pub(crate) fn panel(changes: Changes, on_commit: impl Fn() + Clone + 'static) -> impl IntoElement {
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(view().px_3().py_2().child(text("Changes")))
        .child(
            view().flex_1().min_h(px(0.0)).child(
                h_resizable()
                    .handle_class("bg-border")
                    .child(
                        resizable_panel().size(px(300.0)).min_size(px(190.0)).child(
                            v_resizable()
                                .handle_class("bg-border")
                                .child(
                                    resizable_panel().child(
                                        view()
                                            .flex_1()
                                            .min_h(px(0.0))
                                            .child(file_group(changes, false))
                                            .child(file_group(changes, true)),
                                    ),
                                )
                                .child(
                                    resizable_panel()
                                        .size(px(165.0))
                                        .min_size(px(112.0))
                                        .child(composer(changes, on_commit)),
                                ),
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
                                            changes.file.get().unwrap_or_else(|| "Diff".into())
                                        }))
                                        .child(
                                            button()
                                                .child(text(move || {
                                                    if changes.split.get() {
                                                        "Unified"
                                                    } else {
                                                        "Side by side"
                                                    }
                                                }))
                                                .on_press(move || {
                                                    changes.split.update(|split| *split = !*split)
                                                }),
                                        ),
                                )
                                .child(dynamic(move || {
                                    changes.preview.with(|preview| {
                                        let preview = preview.as_ref()?;
                                        if preview.truncated {
                                            Some(text("Diff preview truncated"))
                                        } else if preview
                                            .diff
                                            .files
                                            .iter()
                                            .all(|file| file.hunks.is_empty())
                                        {
                                            Some(text("No textual diff"))
                                        } else {
                                            None
                                        }
                                    })
                                }))
                                .child(history_view::diff_panel(
                                    changes.file,
                                    changes.preview,
                                    changes.split,
                                )),
                        ),
                    ),
            ),
        )
}

fn file_group(changes: Changes, staged: bool) -> impl IntoElement {
    let label = if staged { "Staged" } else { "Unstaged" };
    let action = if staged { "Unstage" } else { "Stage" };
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px_2()
                .child(text(label))
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .child(
                            button()
                                .child(text(action))
                                .disabled(move || {
                                    changes.busy()
                                        || !changes.selected.with(|selection| {
                                            selection
                                                .as_ref()
                                                .is_some_and(|file| file.staged == staged)
                                        })
                                })
                                .on_press(move || changes.edit_index(staged, false)),
                        )
                        .child(
                            button()
                                .child(text(if staged { "Unstage All" } else { "Stage All" }))
                                .disabled(move || {
                                    changes.busy()
                                        || !changes.snapshot.with(|snapshot| {
                                            snapshot.as_ref().is_some_and(|snapshot| {
                                                snapshot
                                                    .status
                                                    .files
                                                    .iter()
                                                    .any(|file| file.staged == staged)
                                            })
                                        })
                                })
                                .on_press(move || changes.edit_index(staged, true)),
                        )
                        .child(dynamic(move || {
                            (!staged).then(|| {
                                button()
                                    .child(text("Discard"))
                                    .disabled(move || {
                                        changes.busy()
                                            || !changes.selected.with(|selection| {
                                                selection.as_ref().is_some_and(|file| !file.staged)
                                            })
                                    })
                                    .on_press(move || changes.discard_selected())
                            })
                        })),
                ),
        )
        .child(
            tree()
                .accessibility_label(label)
                .items(move || {
                    changes.snapshot.with(|snapshot| {
                        snapshot
                            .iter()
                            .flat_map(|snapshot| &snapshot.status.files)
                            .filter(|file| file.staged == staged)
                            .map(|file| TreeItem::new(file.path.clone(), file.path.clone()))
                            .collect::<Vec<_>>()
                    })
                })
                .selected(move || {
                    SelectValue::from(changes.selected.with(|selected| {
                        selected
                            .as_ref()
                            .filter(|file| file.staged == staged)
                            .map(|file| SharedString::from(file.path.clone()))
                    }))
                })
                .on_selected_change(move |path: &SharedString| {
                    changes.select_path(staged, path.as_ref())
                })
                .flex_1(),
        )
}

fn composer(changes: Changes, on_commit: impl Fn() + Clone + 'static) -> impl IntoElement {
    view()
        .flex_1()
        .gap_2()
        .p_2()
        .child(
            input()
                .multiline(true)
                .label("Commit message")
                .placeholder("Commit message")
                .value(move || changes.draft())
                .on_change(move |draft: &str| changes.set_draft(draft))
                .flex_1(),
        )
        .child(
            button()
                .child(text("Commit"))
                .disabled(move || {
                    changes.busy()
                        || !has_message(&changes.draft())
                        || !changes.snapshot.with(|snapshot| {
                            snapshot.as_ref().is_some_and(|snapshot| {
                                snapshot.status.files.iter().any(|file| file.staged)
                            })
                        })
                })
                .on_press(move || {
                    if let Some(expected) = changes.snapshot.with_untracked(|snapshot| {
                        snapshot.as_ref().map(|snapshot| snapshot.target.clone())
                    }) {
                        changes.apply(
                            Write::Commit {
                                message: changes.draft(),
                                expected,
                            },
                            on_commit.clone(),
                        );
                    }
                }),
        )
}
