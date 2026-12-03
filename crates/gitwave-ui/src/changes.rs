use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use gitwave_core::domain::{
    diff::DiffLineKind,
    error::Result,
    working_copy::{FileChange, WorkingCopy},
    workspace::RepoRef,
};
use gitwave_core::infrastructure::git::{
    conflict::{self, TextConflict},
    diff_preview::{self, DiffPreview},
    git2_adapter::open_local,
    partial,
    working_copy::{self, CommitTarget},
};
use nsh_base::{
    DiffHunk, DiffLineRange, DiffSide, SelectValue, TreeItem, alert_dialog, button, dialog,
    h_resizable, resizable_panel, tree, v_resizable,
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
    index_patch: Signal<Option<partial::Preview>>,
    line_range: Signal<Option<DiffLineRange>>,
    split: Signal<bool>,
    drafts: Signal<HashMap<String, String>>,
    writing: Signal<bool>,
    confirming: Signal<bool>,
    refreshing: Signal<bool>,
    loading_preview: Signal<bool>,
    read_request: Signal<u64>,
    diff_request: Signal<u64>,
    resolution: Signal<Option<Resolution>>,
    resolution_text: Signal<String>,
    resolution_error: Signal<Option<SharedString>>,
    resolution_request: Signal<u64>,
}

impl Changes {
    pub(crate) fn new(
        repository: Signal<Option<RepoRef>>,
        notice: Signal<SharedString>,
        visible: Signal<bool>,
        writing: Signal<bool>,
    ) -> Self {
        Self {
            repository,
            notice,
            visible,
            snapshot: signal(None),
            selected: signal(None),
            file: signal(None),
            preview: signal_with(None, SignalEquals::Never),
            index_patch: signal_with(None, SignalEquals::Never),
            line_range: signal(None),
            split: signal(false),
            drafts: signal(HashMap::new()),
            writing,
            confirming: signal(false),
            refreshing: signal(false),
            loading_preview: signal(false),
            read_request: signal(0),
            diff_request: signal(0),
            resolution: signal_with(None, SignalEquals::Never),
            resolution_text: signal(String::new()),
            resolution_error: signal(None),
            resolution_request: signal(0),
        }
    }

    pub(crate) fn hide(self) {
        self.close_resolution();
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
            self.close_resolution();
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
        self.index_patch.set(None);
        self.line_range.set(None);
    }

    fn select(self, file: FileChange) {
        let changed = self
            .selected
            .with_untracked(|selected| selected.as_ref() != Some(&file));
        self.file.set(Some(file.path.clone().into()));
        self.selected.set(Some(file.clone()));
        if changed {
            self.preview.set(None);
            self.index_patch.set(None);
            self.line_range.set(None);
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
                Ok(Ok((preview, index_patch))) => {
                    let token_changed = self.index_patch.with_untracked(|previous| {
                        previous.as_ref().map(|patch| &patch.token)
                            != index_patch.as_ref().map(|patch| &patch.token)
                    });
                    if token_changed {
                        self.line_range.set(None);
                    }
                    self.preview.set(Some(preview));
                    self.index_patch.set(index_patch);
                }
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

    fn edit_hunk(self, index: usize) {
        let Some(file) = self.selected.get_untracked() else {
            return;
        };
        let selection = self.index_patch.with_untracked(|patch| {
            let patch = patch.as_ref()?;
            let hunk = patch.hunks.get(index)?;
            let lines = hunk
                .iter()
                .enumerate()
                .filter(|(_, line)| line.starts_with(['+', '-']))
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            (!lines.is_empty()).then(|| partial::Selection {
                token: patch.token.clone(),
                hunk: index,
                lines,
            })
        });
        if let Some(selection) = selection {
            self.apply(Write::Partial { file, selection }, || {});
        }
    }

    fn selected_lines(self) -> Option<partial::Selection> {
        let file = self.selected.get()?;
        let range = self.line_range.get()?;
        self.index_patch
            .with(|patch| select_patch_lines(patch.as_ref()?, file.staged, range))
    }

    fn edit_lines(self) {
        let Some(file) = self.selected.get_untracked() else {
            return;
        };
        if let Some(selection) = self.selected_lines() {
            self.apply(Write::Partial { file, selection }, || {});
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

    fn open_resolution(self, path: String) {
        let Some(repository) = self.repository.get_untracked() else {
            return;
        };
        if self.writing.get_untracked() {
            return;
        }
        let request = advance(self.resolution_request);
        let captured = repository.clone();
        spawn(async move {
            let result = blocking(move || {
                let repo = open_local(Path::new(&captured.path))?;
                conflict::read_text_conflict(&repo, &path)
            })
            .await;
            if self.resolution_request.get_untracked() != request
                || !self
                    .repository
                    .with_untracked(|current| current.as_ref() == Some(&repository))
            {
                return;
            }
            match result {
                Ok(Ok(source)) => {
                    self.resolution_text
                        .set(initial_resolution(&source).to_owned());
                    self.resolution_error.set(None);
                    self.resolution.set(Some(Resolution {
                        repo: repository,
                        source: Arc::new(source),
                    }));
                }
                Ok(Err(error)) => self.notice.set(error.to_string().into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn close_resolution(self) {
        advance(self.resolution_request);
        self.resolution.set(None);
    }

    fn cancel_resolution(self, source: &TextConflict) {
        if self.busy() {
            return;
        }
        if self
            .resolution_text
            .with_untracked(|text| text == initial_resolution(source))
        {
            self.close_resolution();
            return;
        }
        let request = self.resolution_request.get_untracked();
        self.confirming.set(true);
        let answer = alert_dialog()
            .title("Discard the resolution draft?")
            .cancel("keep", "Keep Editing")
            .destructive("discard", "Discard Draft")
            .close_on_escape(true)
            .show();
        spawn(async move {
            let answer = answer.await;
            self.confirming.set(false);
            if request == self.resolution_request.get_untracked()
                && answer.is_ok_and(|answer| answer.action.as_deref() == Some("discard"))
            {
                self.close_resolution();
            }
        });
    }

    fn save_resolution(self, resolution: Resolution) {
        if self.writing.get_untracked()
            || !self
                .repository
                .with_untracked(|current| current.as_ref() == Some(&resolution.repo))
        {
            return;
        }
        let text = self.resolution_text.get_untracked();
        self.resolution_error.set(None);
        self.apply(
            Write::Resolve {
                source: resolution.source,
                text,
            },
            || {},
        );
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
        let resolution_request = matches!(&action, Write::Resolve { .. })
            .then(|| self.resolution_request.get_untracked());
        let submitted_message = match &action {
            Write::Commit { message, .. } => Some(message.clone()),
            Write::Stage(_)
            | Write::Unstage(_)
            | Write::Discard(_)
            | Write::Partial { .. }
            | Write::Resolve { .. } => None,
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
                Ok(Ok(None)) => {
                    if resolution_request == Some(self.resolution_request.get_untracked()) {
                        self.close_resolution();
                    }
                    self.notice.set(success.into());
                }
                Ok(Err(error)) => self.show_write_error(resolution_request, error.to_string()),
                Err(error) => self.show_write_error(resolution_request, error.to_string()),
            }
            self.refresh(Some(repository), false);
        });
    }

    fn show_write_error(self, resolution_request: Option<u64>, error: String) {
        if resolution_request == Some(self.resolution_request.get_untracked()) {
            self.resolution_error.set(Some(error.clone().into()));
        }
        self.notice.set(error.into());
    }
}

#[derive(Clone)]
struct Resolution {
    repo: RepoRef,
    source: Arc<TextConflict>,
}

enum Write {
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Discard(Vec<String>),
    Partial {
        file: FileChange,
        selection: partial::Selection,
    },
    Resolve {
        source: Arc<TextConflict>,
        text: String,
    },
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
            Self::Partial { file, .. } if file.staged => "Unstaging patch…",
            Self::Partial { .. } => "Staging patch…",
            Self::Resolve { .. } => "Staging resolution…",
            Self::Commit { .. } => "Creating commit…",
        }
    }

    fn success(&self) -> &'static str {
        match self {
            Self::Stage(_) | Self::Unstage(_) | Self::Partial { .. } => "Index updated",
            Self::Discard(_) => "Changes discarded",
            Self::Resolve { .. } => "Conflict resolved",
            Self::Commit { .. } => "Created commit",
        }
    }
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    status: WorkingCopy,
    target: CommitTarget,
    conflicts: Vec<String>,
    merging: bool,
    can_commit: bool,
}

fn read_status(repository: &RepoRef) -> Result<Snapshot> {
    let repo = open_local(Path::new(&repository.path))?;
    let conflicts = conflict::list_conflicts(&repo)?
        .into_iter()
        .map(|file| file.path)
        .collect::<Vec<_>>();
    let mut status = working_copy::status(&repo, &repository.id)?;
    let conflicted: HashSet<_> = conflicts.iter().map(String::as_str).collect();
    status
        .files
        .retain(|file| !conflicted.contains(file.path.as_str()));
    let target = working_copy::commit_target(&repo)?;
    let merging = conflict::is_merge_in_progress(&repo);
    Ok(Snapshot {
        status,
        target,
        conflicts,
        merging,
        can_commit: working_copy::can_commit(&repo),
    })
}

fn has_message(message: &str) -> bool {
    !message
        .trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
        .is_empty()
}

fn read_diff(
    repository: &RepoRef,
    file: &FileChange,
) -> Result<(DiffPreview, Option<partial::Preview>)> {
    let repo = open_local(Path::new(&repository.path))?;
    let preview = diff_preview::preview(
        &repo,
        Some(&file.path),
        Some(file.staged),
        None,
        None,
        false,
    )?;
    let index_patch = (!preview.truncated)
        .then(|| partial::preview(&repo, &file.path, file.staged).ok())
        .flatten()
        .filter(|patch| patch_matches_display(patch, &preview, file.staged));
    Ok((preview, index_patch))
}

struct PatchLine<'a> {
    index: usize,
    old: bool,
    row: u32,
    content: &'a str,
}

fn changed_lines(hunk: &[String]) -> Option<Vec<PatchLine<'_>>> {
    let mut header = hunk.first()?.split_whitespace();
    let mut old = patch_line_start(header.nth(1)?)?;
    let mut new = patch_line_start(header.next()?)?;
    let mut result = Vec::new();
    for (index, line) in hunk.iter().enumerate().skip(1) {
        let (old_side, row) = match line.as_bytes().first() {
            Some(b'-') => {
                let row = old;
                old += 1;
                (true, row)
            }
            Some(b'+') => {
                let row = new;
                new += 1;
                (false, row)
            }
            Some(b' ') => {
                old += 1;
                new += 1;
                continue;
            }
            _ => return None,
        };
        result.push(PatchLine {
            index,
            old: old_side,
            row,
            content: line[1..].trim_end_matches(['\r', '\n']),
        });
    }
    Some(result)
}

fn patch_line_start(range: &str) -> Option<u32> {
    let start = range.get(1..)?.split(',').next()?.parse::<u32>().ok()?;
    Some(start.saturating_sub(1))
}

fn patch_matches_display(patch: &partial::Preview, preview: &DiffPreview, staged: bool) -> bool {
    let Some(file) = preview.diff.files.first() else {
        return false;
    };
    file.hunks.len() == patch.hunks.len()
        && file.hunks.iter().zip(&patch.hunks).all(|(shown, hunk)| {
            let Some(lines) = changed_lines(hunk) else {
                return false;
            };
            let mut actual: Vec<_> = lines
                .iter()
                .map(|line| (line.old != staged, line.row, line.content))
                .collect();
            actual.sort_unstable();
            let mut expected: Vec<_> = shown
                .lines
                .iter()
                .filter_map(|line| match line.kind {
                    DiffLineKind::Added => line
                        .new_line_no
                        .map(|row| (false, row.saturating_sub(1), line.content.as_str())),
                    DiffLineKind::Removed => line
                        .old_line_no
                        .map(|row| (true, row.saturating_sub(1), line.content.as_str())),
                    DiffLineKind::Context => None,
                })
                .collect();
            expected.sort_unstable();
            actual == expected
        })
}

fn select_patch_lines(
    patch: &partial::Preview,
    staged: bool,
    range: DiffLineRange,
) -> Option<partial::Selection> {
    let old_side = (range.side == DiffSide::Old) != staged;
    let mut selection = None;
    for (hunk, raw) in patch.hunks.iter().enumerate() {
        let lines: Vec<_> = changed_lines(raw)?
            .into_iter()
            .filter(|line| line.old == old_side && (range.start..=range.end).contains(&line.row))
            .map(|line| line.index)
            .collect();
        if !lines.is_empty() {
            if selection.is_some() {
                return None;
            }
            selection = Some(partial::Selection {
                token: patch.token.clone(),
                hunk,
                lines,
            });
        }
    }
    selection
}

fn write_repository(repository: &RepoRef, write: Write) -> Result<Option<String>> {
    let repo = open_local(Path::new(&repository.path))?;
    match write {
        Write::Stage(paths) => working_copy::stage_paths(&repo, &paths).map(|()| None),
        Write::Unstage(paths) => working_copy::unstage_paths(&repo, &paths).map(|()| None),
        Write::Discard(paths) => {
            working_copy::discard_worktree_changes(&repo, &paths).map(|()| None)
        }
        Write::Partial { file, selection } => {
            partial::apply(&repo, &file.path, file.staged, selection).map(|()| None)
        }
        Write::Resolve { source, text } => {
            conflict::resolve_text_conflict(&repo, &source, &text).map(|()| None)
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
                                            .child(dynamic(move || {
                                                changes
                                                    .snapshot
                                                    .with(|snapshot| {
                                                        snapshot.as_ref().is_some_and(|snapshot| {
                                                            !snapshot.conflicts.is_empty()
                                                        })
                                                    })
                                                    .then(|| conflicts_group(changes))
                                            }))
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
                                        .child(line_tools(changes))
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
                                .child(partial_diff(changes)),
                        ),
                    ),
            ),
        )
        .child(dynamic(move || {
            changes
                .resolution
                .get()
                .map(|resolution| resolution_dialog(changes, resolution))
        }))
}

fn conflicts_group(changes: Changes) -> impl IntoElement {
    let selection: Signal<Option<SharedString>> = signal(None);
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            view()
                .flex_row()
                .justify_between()
                .items_center()
                .px_2()
                .child(text("Conflicts"))
                .child(
                    button()
                        .child(text("Resolve"))
                        .disabled(move || changes.busy() || selection.with(Option::is_none))
                        .on_press(move || {
                            if let Some(path) = selection.get_untracked() {
                                changes.open_resolution(path.to_string());
                            }
                        }),
                ),
        )
        .child(
            tree()
                .accessibility_label("Conflicts")
                .items(move || {
                    changes.snapshot.with(|snapshot| {
                        snapshot
                            .iter()
                            .flat_map(|snapshot| &snapshot.conflicts)
                            .map(|path| TreeItem::new(path.clone(), path.clone()))
                            .collect::<Vec<_>>()
                    })
                })
                .selected(move || SelectValue::from(selection.get()))
                .on_selected_change(move |path: &SharedString| selection.set(Some(path.clone())))
                .on_action(move |path: &SharedString| changes.open_resolution(path.to_string()))
                .flex_1(),
        )
}

fn initial_resolution(source: &TextConflict) -> &str {
    source
        .sides
        .working
        .as_deref()
        .or(source.sides.ours.as_deref())
        .or(source.sides.theirs.as_deref())
        .unwrap_or_default()
}

fn resolution_dialog(changes: Changes, resolution: Resolution) -> impl IntoElement {
    let sides = &resolution.source.sides;
    let mut controls = view().flex_row().gap_2();
    for (label, content) in [
        ("Use Ours", sides.ours.clone()),
        ("Use Theirs", sides.theirs.clone()),
        ("Use Base", sides.base.clone()),
    ] {
        if let Some(content) = content {
            controls = controls.child(
                button()
                    .child(text(label))
                    .disabled(move || changes.busy())
                    .on_press(move || changes.resolution_text.set(content.clone())),
            );
        }
    }
    let cancel = resolution.source.clone();
    let escape = cancel.clone();
    dialog()
        .label("Resolve Text Conflict")
        .on_cancel(move || changes.cancel_resolution(&escape))
        .child(
            view()
                .size_full()
                .gap_3()
                .p_4()
                .child(text(format!("Resolve {}", sides.path)))
                .child(controls)
                .child(
                    input()
                        .multiline(true)
                        .label("Resolved text")
                        .readonly(move || changes.writing.get())
                        .value(changes.resolution_text)
                        .on_change(move |text: &str| changes.resolution_text.set(text.to_owned()))
                        .h(px(250.0)),
                )
                .child(dynamic(move || changes.resolution_error.get().map(text)))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(
                            button()
                                .child(text("Cancel"))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.cancel_resolution(&cancel)),
                        )
                        .child(
                            button()
                                .child(text("Stage Resolution"))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.save_resolution(resolution.clone())),
                        ),
                ),
        )
}

fn partial_diff(changes: Changes) -> impl IntoElement {
    history_view::diff_panel(changes.file, changes.preview, changes.split)
        .on_line_selection_change(move |selection: &Option<DiffLineRange>| {
            changes.line_range.set(*selection);
        })
        .render_hunk_actions(move |hunk: &DiffHunk| {
            let index = hunk.index as usize;
            dynamic(move || {
                changes
                    .index_patch
                    .with(|patch| {
                        patch
                            .as_ref()
                            .is_some_and(|patch| index < patch.hunks.len())
                    })
                    .then(|| {
                        button()
                            .child(text(move || {
                                if changes
                                    .selected
                                    .with(|file| file.as_ref().is_some_and(|file| file.staged))
                                {
                                    "Unstage Hunk"
                                } else {
                                    "Stage Hunk"
                                }
                            }))
                            .disabled(move || changes.busy())
                            .on_press(move || changes.edit_hunk(index))
                    })
            })
        })
}

fn line_tools(changes: Changes) -> impl IntoElement {
    dynamic(move || {
        changes.line_range.with(Option::is_some).then(|| {
            button()
                .child(text(move || {
                    if changes
                        .selected
                        .with(|file| file.as_ref().is_some_and(|file| file.staged))
                    {
                        "Unstage Selected Lines"
                    } else {
                        "Stage Selected Lines"
                    }
                }))
                .disabled(move || changes.busy() || changes.selected_lines().is_none())
                .on_press(move || changes.edit_lines())
        })
    })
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
                .child(text(move || {
                    if changes
                        .snapshot
                        .with(|snapshot| snapshot.as_ref().is_some_and(|snapshot| snapshot.merging))
                    {
                        "Commit Merge"
                    } else {
                        "Commit"
                    }
                }))
                .disabled(move || {
                    changes.busy()
                        || !has_message(&changes.draft())
                        || !changes.snapshot.with(|snapshot| {
                            snapshot.as_ref().is_some_and(|snapshot| {
                                snapshot.can_commit
                                    && snapshot.conflicts.is_empty()
                                    && (snapshot.merging
                                        || snapshot.status.files.iter().any(|file| file.staged))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_a_staged_line_uses_the_reversed_index_patch() {
        let patch = partial::Preview {
            token: "index".into(),
            hunks: vec![
                ["@@ -7,2 +7,2 @@", "-after\n", "+before\n", " context\n"]
                    .map(str::to_owned)
                    .to_vec(),
            ],
        };
        let mut range = DiffLineRange::default();
        range.side = DiffSide::New;
        range.start = 6;
        range.end = 6;
        let staged = select_patch_lines(&patch, true, range).unwrap();
        let unstaged = select_patch_lines(&patch, false, range).unwrap();
        assert_eq!(staged.lines, [1]);
        assert_eq!(unstaged.lines, [2]);
    }
}
