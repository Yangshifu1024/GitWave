use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use gitwave_core::application::desktop_services::{
    DiffPreview, InteractiveRebaseKind, LineCounts, PatchPreview, PatchSelection, TextConflict,
    changes::{self as repository_changes, Snapshot, Write, read_status, write_repository},
};
use gitwave_core::application::{
    AppContext, branch_checkout::rebase::prepare_paused_rebase, use_cases::ai_preview::AiTask,
};
use gitwave_core::domain::{
    diff::DiffLineKind,
    error::Result,
    working_copy::{FileChange, FileStatusKind, WorkingCopy},
    workspace::{RepoRef, RepoStatus},
};
use nsh_base::{
    DiffHunk, DiffIndicators, DiffLineRange, DiffSide, SelectValue, TreeEntry, TreeItem, button,
    checkbox, menu_item, tree,
};
use nsh_core::{
    element::{KeyOptions, input, on_key_with},
    keymap::{OverFocused, When},
    prelude::*,
    t,
};

use crate::{ai_preview::AiPreview, history_view};

const MIN_POLL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_VISIBLE_POLL_INTERVAL: Duration = Duration::from_secs(30);
const MAX_BACKGROUND_POLL_INTERVAL: Duration = Duration::from_secs(60);

fn poll_interval_for(last_scan: Duration, visible: bool) -> Duration {
    if visible {
        last_scan
            .saturating_mul(8)
            .clamp(MIN_POLL_INTERVAL, MAX_VISIBLE_POLL_INTERVAL)
    } else {
        last_scan
            .saturating_mul(20)
            .clamp(MIN_POLL_INTERVAL, MAX_BACKGROUND_POLL_INTERVAL)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Changes {
    owner: Owner,
    confirmations: crate::confirmation::Confirmations,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    notice: Signal<SharedString>,
    visible: Signal<bool>,
    snapshot: Signal<Option<Snapshot>>,
    line_counts: Signal<LineCounts>,
    status_verified: Signal<bool>,
    file_selections: Stored<HashMap<String, (String, bool)>>,
    last_scan: Stored<Duration>,
    selected: Signal<Option<FileChange>>,
    file: Signal<Option<SharedString>>,
    preview: Signal<Option<DiffPreview>>,
    index_patch: Signal<Option<PatchPreview>>,
    line_range: Signal<Option<DiffLineRange>>,
    split: Signal<bool>,
    drafts: Signal<HashMap<String, String>>,
    prior_ai_drafts: Signal<HashMap<String, String>>,
    ai_message: AiPreview,
    amend_drafts: Signal<HashMap<String, AmendDraft>>,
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
    conflict_explanation: AiPreview,
    ignore_rules: crate::ignore_rules::IgnoreRules,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FixupAvailability {
    Ready,
    OperationInProgress,
    NoStagedChanges,
}

impl Changes {
    pub(crate) fn poll_interval(self) -> Duration {
        let last = self.last_scan.with(|duration| *duration);
        poll_interval_for(last, self.visible.get_untracked())
    }

    pub(crate) fn verified_change_count(self) -> Option<usize> {
        if self.status_verified.get() {
            self.change_count()
        } else {
            None
        }
    }

    pub(crate) fn change_count(self) -> Option<usize> {
        self.with_current_snapshot(|snapshot| snapshot.unique_change_count)
    }

    pub(crate) fn fixup_availability(self) -> FixupAvailability {
        self.with_current_snapshot(|snapshot| {
            if !snapshot.can_commit
                || snapshot.merging
                || snapshot.rebase_paused
                || !snapshot.conflicts.is_empty()
            {
                FixupAvailability::OperationInProgress
            } else if snapshot.staged_count == 0 {
                FixupAvailability::NoStagedChanges
            } else {
                FixupAvailability::Ready
            }
        })
        .unwrap_or(FixupAvailability::NoStagedChanges)
    }

    pub(crate) fn commit_target_untracked(
        self,
    ) -> Option<gitwave_core::application::desktop_services::CommitTarget> {
        self.repository.with_untracked(|selected| {
            let repository = selected
                .as_ref()
                .filter(|repo| repo.status == RepoStatus::Active)?;
            self.snapshot.with_untracked(|snapshot| {
                snapshot
                    .as_ref()
                    .filter(|snapshot| snapshot.status.repo_id == repository.id)
                    .map(|snapshot| snapshot.target.clone())
            })
        })
    }

    /// Return working-copy header metadata for Sync without cloning the entire
    /// dirty-file list (which may contain tens of thousands of entries).
    pub(crate) fn working_copy(self) -> Option<WorkingCopy> {
        self.with_current_snapshot(|snapshot| WorkingCopy {
            repo_id: snapshot.status.repo_id.clone(),
            branch: snapshot.status.branch.clone(),
            upstream: snapshot.status.upstream.clone(),
            sha: snapshot.status.sha.clone(),
            head_message: snapshot.status.head_message.clone(),
            ahead: snapshot.status.ahead,
            behind: snapshot.status.behind,
            files: Vec::new(),
        })
    }

    pub(crate) fn can_stash(self) -> bool {
        !self.busy()
            && self
                .with_current_snapshot(|snapshot| {
                    !snapshot.status.files.is_empty()
                        && snapshot.conflicts.is_empty()
                        && !snapshot.merging
                        && !snapshot.rebase_paused
                })
                .unwrap_or(false)
    }

    fn with_current_snapshot<T>(self, read: impl FnOnce(&Snapshot) -> T) -> Option<T> {
        self.repository.with(|selected| {
            let repository = selected
                .as_ref()
                .filter(|repo| repo.status == RepoStatus::Active)?;
            self.snapshot.with(|snapshot| {
                snapshot
                    .as_ref()
                    .filter(|snapshot| snapshot.status.repo_id == repository.id)
                    .map(read)
            })
        })
    }

    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        notice: Signal<SharedString>,
        visible: Signal<bool>,
        writing: Signal<bool>,
        confirmations: crate::confirmation::Confirmations,
    ) -> Self {
        Self {
            owner: Owner::current(),
            confirmations,
            context,
            repository,
            notice,
            visible,
            snapshot: signal(None),
            line_counts: signal(HashMap::new()),
            status_verified: signal(false),
            file_selections: stored(HashMap::new()),
            last_scan: stored(Duration::ZERO),
            selected: signal(None),
            file: signal(None),
            preview: signal_with(None, SignalEquals::Never),
            index_patch: signal_with(None, SignalEquals::Never),
            line_range: signal(None),
            split: signal(false),
            drafts: signal(HashMap::new()),
            prior_ai_drafts: signal(HashMap::new()),
            ai_message: AiPreview::new(repository),
            amend_drafts: signal(HashMap::new()),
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
            conflict_explanation: AiPreview::new(repository),
            ignore_rules: crate::ignore_rules::IgnoreRules::new(
                context, repository, notice, writing,
            ),
        }
    }

    pub(crate) fn hide(self) {
        self.close_resolution();
        self.ignore_rules.close();
        self.ai_message.close();
        self.line_counts.set(HashMap::new());
        self.clear_selection();
    }

    pub(crate) fn refresh(self, repository: Option<RepoRef>, reset: bool) {
        if !reset && (self.refreshing.get_untracked() || self.writing.get_untracked()) {
            return;
        }
        let request = advance(self.read_request);
        if reset {
            self.status_verified.set(false);
            self.hide();
            self.snapshot.set(None);
            self.last_scan.replace(Duration::ZERO);
        }
        let Some(repository) = repository.filter(|repo| repo.status == RepoStatus::Active) else {
            self.refreshing.set(false);
            return;
        };
        self.refreshing.set(true);
        let include_line_counts = self.visible.get_untracked();
        crate::ui::spawn_for(self.owner, async move {
            let target = repository.clone();
            let result = blocking(move || {
                let started = Instant::now();
                let outcome = read_status(&target, include_line_counts);
                (outcome, started.elapsed())
            })
            .await;
            if request != self.read_request.get_untracked() {
                return;
            }
            self.refreshing.set(false);
            if self
                .repository
                .with_untracked(|current| current.as_ref() != Some(&repository))
            {
                return;
            }
            let (result, elapsed) = match result {
                Ok((outcome, elapsed)) => (Ok(outcome), elapsed),
                Err(error) => (Err(error), Duration::ZERO),
            };
            self.last_scan.replace(elapsed);
            if !matches!(&result, Ok(Ok(_))) {
                self.status_verified.set(false);
                self.line_counts.set(HashMap::new());
            }
            match result {
                Ok(Ok((snapshot, counts))) => {
                    let visible = self.visible.get_untracked();
                    let (changed, next) = self.snapshot.with_untracked(|previous| {
                        let next = visible
                            .then(|| {
                                self.file_selections.with(|selections| {
                                    let (path, staged) = selections.get(&repository.id)?;
                                    reconcile_file(
                                        path,
                                        *staged,
                                        previous.as_ref().map_or(&[], |snapshot| {
                                            snapshot.status.files.as_slice()
                                        }),
                                        &snapshot.status.files,
                                    )
                                    .cloned()
                                })
                            })
                            .flatten();
                        (previous.as_ref() != Some(&snapshot), next)
                    });
                    if changed {
                        self.snapshot.set(Some(snapshot));
                    }
                    if visible && include_line_counts {
                        self.line_counts.set(counts);
                    }
                    self.status_verified.set(true);
                    if visible {
                        match next {
                            Some(file)
                                if self.selected.with_untracked(|selected| {
                                    selected.as_ref() != Some(&file)
                                }) =>
                            {
                                self.select(file)
                            }
                            Some(file) if changed || !self.loading_preview.get_untracked() => {
                                self.load_preview(file)
                            }
                            Some(_) => {}
                            None => {
                                self.clear_selection();
                                self.file_selections
                                    .with(|selections| selections.remove(&repository.id));
                            }
                        }
                    }
                }
                Ok(Err(error)) if self.visible.get_untracked() => {
                    self.notice.set(crate::locale::error_message(&error).into())
                }
                Err(error) if self.visible.get_untracked() => {
                    self.notice.set(error.to_string().into())
                }
                _ => {}
            }
            // Visibility can change while the background status scan is running.
            // Finish it before starting the one pass that also counts lines.
            if !include_line_counts
                && self.visible.get_untracked()
                && request == self.read_request.get_untracked()
            {
                self.refresh(Some(repository), false);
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
        if let Some(id) = self
            .repository
            .with_untracked(|repo| repo.as_ref().map(|repo| repo.id.clone()))
        {
            self.file_selections
                .with(|selections| selections.insert(id, (file.path.clone(), file.staged)));
        }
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
        crate::ui::spawn_for(self.owner, async move {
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
                Ok(Err(error)) => self.notice.set(crate::locale::error_message(&error).into()),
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
            let Some(repository) = repository else {
                return String::new();
            };
            self.amend_drafts.with(|amends| {
                if let Some(amend) = amends.get(&repository.id) {
                    amend.message.clone()
                } else {
                    self.drafts
                        .with(|drafts| drafts.get(&repository.id).cloned().unwrap_or_default())
                }
            })
        })
    }

    fn set_draft(self, draft: &str) {
        if let Some(repository) = self.repository.get_untracked() {
            if self
                .amend_drafts
                .with_untracked(|amends| amends.contains_key(&repository.id))
            {
                self.amend_drafts.update(|amends| {
                    if let Some(amend) = amends.get_mut(&repository.id) {
                        amend.message = draft.to_owned();
                    }
                });
            } else {
                self.drafts.update(|drafts| {
                    drafts.insert(repository.id, draft.to_owned());
                });
            }
        }
    }

    fn is_amending(self) -> bool {
        self.repository.with(|repo| {
            repo.as_ref().is_some_and(|repo| {
                self.amend_drafts
                    .with(|drafts| drafts.contains_key(&repo.id))
            })
        })
    }

    fn amend_target_changed(self) -> bool {
        self.repository.with(|repo| {
            let Some(repo) = repo else { return false };
            self.amend_drafts.with(|drafts| {
                drafts.get(&repo.id).is_some_and(|draft| {
                    self.snapshot.with(|snapshot| {
                        snapshot
                            .as_ref()
                            .is_some_and(|snapshot| !draft.matches(repo, snapshot))
                    })
                })
            })
        })
    }

    fn prepare_amend(self, focus_message: impl Fn() + 'static) {
        if self.busy() {
            return;
        }
        let Some(repo) = self.repository.get_untracked() else {
            return;
        };
        let amend = self.snapshot.with_untracked(|snapshot| {
            let snapshot = snapshot.as_ref().filter(|snapshot| snapshot.can_amend())?;
            let copy = &snapshot.status;
            if copy.repo_id != repo.id {
                return None;
            }
            let draft = AmendDraft {
                path: repo.path.clone(),
                branch: copy.branch.clone(),
                head: copy.sha.clone(),
                message: copy.head_message.clone()?,
            };
            Some((draft, copy.upstream.is_some()))
        });
        let Some((draft, has_upstream)) = amend else {
            return;
        };
        self.confirming.set(true);
        let answer = self
            .confirmations
            .alert()
            .title(t!("changes.amend.title"))
            .description(t!("changes.amend.description"))
            .warning(has_upstream.then(|| t!("changes.amend.pushedWarning").into()))
            .description_gap(if has_upstream { 6.0 } else { 22.0 })
            .split_actions(0.30)
            .cancel("cancel", nsh_core::t!("common.cancel"))
            .action("amend", t!("changes.amend.confirm"))
            .show();
        crate::ui::spawn_for(self.owner, async move {
            let answer = answer.await;
            self.confirming.set(false);
            if !self.visible.get_untracked() || !self.is_current(&repo.id) {
                return;
            }
            match answer {
                Ok(answer) if answer.action == Some("amend") => {
                    if self.snapshot.with_untracked(|snapshot| {
                        snapshot.as_ref().is_some_and(|snapshot| {
                            snapshot.can_amend() && draft.matches(&repo, snapshot)
                        })
                    }) {
                        self.amend_drafts.update(|drafts| {
                            drafts.insert(repo.id, draft);
                        });
                        focus_message();
                    } else {
                        self.notice.set(nsh_core::t!("changes.amend.reopen").into());
                    }
                }
                Ok(_) => {}
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn cancel_amend(self) {
        if !self.writing.get_untracked()
            && let Some(repo) = self.repository.get_untracked()
        {
            self.amend_drafts.update(|drafts| {
                drafts.remove(&repo.id);
            });
        }
    }

    fn can_submit(self) -> bool {
        if self.busy() || !has_message(&self.draft()) {
            return false;
        }
        self.repository.with(|repo| {
            let Some(repo) = repo else { return false };
            self.snapshot.with(|snapshot| {
                let Some(snapshot) = snapshot
                    .as_ref()
                    .filter(|snapshot| snapshot.status.repo_id == repo.id)
                else {
                    return false;
                };
                self.amend_drafts.with(|drafts| {
                    if let Some(draft) = drafts.get(&repo.id) {
                        snapshot.can_amend() && draft.matches(repo, snapshot)
                    } else {
                        snapshot.can_commit
                            && snapshot.conflicts.is_empty()
                            && (snapshot.merging
                                || snapshot.status.files.iter().any(|file| file.staged))
                    }
                })
            })
        })
    }

    fn can_suggest(self) -> bool {
        !self.busy()
            && !self.is_amending()
            && self.repository.with(|repo| {
                let Some(repo) = repo else { return false };
                self.snapshot.with(|snapshot| {
                    snapshot.as_ref().is_some_and(|snapshot| {
                        snapshot.status.repo_id == repo.id
                            && snapshot.conflicts.is_empty()
                            && !snapshot.status.files.is_empty()
                            && !snapshot.rebase_paused
                    })
                })
            })
    }

    fn suggest(self, direct: bool) {
        if !self.can_suggest() {
            return;
        }
        let (Some(context), Some(repo)) = (
            self.context.get_untracked(),
            self.repository.get_untracked(),
        ) else {
            return;
        };
        let task = AiTask::CommitMessage {
            repo_id: Some(repo.id.clone()),
        };
        if direct {
            self.ai_message.explain(context, repo, task);
        } else {
            self.ai_message.open(context, repo, task);
        }
    }

    fn use_suggestion(self, message: &str) {
        if !self.can_suggest() || !has_message(message) {
            return;
        }
        if let Some(repo) = self.repository.get_untracked() {
            let prior = untracked(|| self.draft());
            self.prior_ai_drafts.update(|drafts| {
                drafts.insert(repo.id, prior);
            });
            self.set_draft(message);
            self.ai_message.close();
        }
    }

    fn restore_draft(self) {
        if self.busy() || self.is_amending() {
            return;
        }
        if let Some(repo) = self.repository.get_untracked() {
            let mut prior = None;
            self.prior_ai_drafts
                .update(|drafts| prior = drafts.remove(&repo.id));
            if let Some(prior) = prior {
                self.set_draft(&prior);
            }
        }
    }

    fn submit(self, on_commit: impl Fn() + Clone + 'static) {
        if !self.visible.get_untracked() || !self.can_submit() {
            return;
        }
        let amend = self.repository.with_untracked(|repo| {
            let repo = repo.as_ref()?;
            self.amend_drafts.with_untracked(|drafts| {
                drafts
                    .get(&repo.id)
                    .map(|draft| (draft.branch.clone(), draft.head.clone()))
            })
        });
        if let Some(expected) = self
            .snapshot
            .with_untracked(|snapshot| snapshot.as_ref().map(|snapshot| snapshot.target.clone()))
        {
            self.apply(
                Write::Commit {
                    message: self.draft(),
                    expected,
                    amend,
                },
                on_commit,
            );
        }
    }

    fn busy(self) -> bool {
        self.writing.get() || self.confirming.get() || self.repository.with(Option::is_none)
    }

    pub(crate) fn index_idle(self) -> bool {
        !self.writing.get()
    }

    fn file_count(self, staged: bool) -> usize {
        self.with_current_snapshot(|snapshot| {
            if staged {
                snapshot.staged_count
            } else {
                snapshot.unstaged_count
            }
        })
        .unwrap_or_default()
    }

    fn edit_index(self, staged: bool, path: Option<&str>) {
        if self.busy() {
            return;
        }
        let paths: Vec<_> = self.snapshot.with_untracked(|snapshot| {
            let mut seen = HashSet::new();
            snapshot
                .iter()
                .flat_map(|snapshot| &snapshot.status.files)
                .filter(|file| file.staged == staged && path.is_none_or(|path| path == file.path))
                .flat_map(|file| {
                    std::iter::once(file.path.as_str()).chain(file.old_path.as_deref())
                })
                .filter(|path| seen.insert(*path))
                .map(str::to_owned)
                .collect()
        });
        if !paths.is_empty() {
            self.apply(
                if staged {
                    Write::Unstage(paths)
                } else if path.is_none() {
                    Write::StageSnapshot(paths)
                } else {
                    Write::Stage(paths)
                },
                || {},
            );
        }
    }

    fn edit_selected_index(self, staged: bool) {
        if let Some(file) = self
            .selected
            .get_untracked()
            .filter(|file| file.staged == staged)
        {
            self.edit_index(staged, Some(&file.path));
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
            (!lines.is_empty()).then(|| PatchSelection {
                token: patch.token.clone(),
                hunk: index,
                lines,
            })
        });
        if let Some(selection) = selection {
            self.apply(Write::Partial { file, selection }, || {});
        }
    }

    fn selected_lines(self) -> Option<PatchSelection> {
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
        if let Some(file) = self
            .selected
            .get_untracked()
            .filter(|selected| self.unstaged_file(&selected.path).as_ref() == Some(selected))
        {
            self.discard_file(file);
        }
    }

    fn unstaged_file(self, path: &str) -> Option<FileChange> {
        self.snapshot.with(|snapshot| {
            snapshot
                .as_ref()?
                .status
                .files
                .iter()
                .find(|file| !file.staged && file.path == path)
                .cloned()
        })
    }

    fn discard_file(self, file: FileChange) {
        if self.confirming.get_untracked() || self.writing.get_untracked() {
            return;
        }
        let Some(repository) = self.repository.get_untracked() else {
            return;
        };
        if file.staged {
            return;
        }
        let untracked = file.kind == FileStatusKind::Untracked;
        let title = t!("changes.discard.singleTitle", path = &file.path);
        let (description, action) = if untracked {
            (
                t!(
                    "changes.discard.singleUntrackedDescription",
                    path = &file.path
                ),
                t!("changes.discard.deleteFile"),
            )
        } else {
            (
                t!(
                    "changes.discard.singleTrackedDescription",
                    path = &file.path
                ),
                t!("changes.action.discard"),
            )
        };
        let paths = std::iter::once(file.path.clone())
            .chain(file.old_path.filter(|old| old != &file.path))
            .collect();
        self.confirming.set(true);
        let answer = self
            .confirmations
            .alert()
            .title(title)
            .description(description)
            .description_gap(26.0)
            .split_actions(0.30)
            .cancel("cancel", nsh_core::t!("common.cancel"))
            .destructive("discard", action)
            .show();
        crate::ui::spawn_for(self.owner, async move {
            let result = answer.await;
            self.confirming.set(false);
            if !self.visible.get_untracked() || !self.is_current(&repository.id) {
                return;
            }
            match result {
                Ok(answer) if answer.action == Some("discard") => {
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
        crate::ui::spawn_for(self.owner, async move {
            let result =
                blocking(move || repository_changes::read_conflict(&captured, &path)).await;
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
                Ok(Err(error)) => self.notice.set(crate::locale::error_message(&error).into()),
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn close_resolution(self) {
        advance(self.resolution_request);
        self.resolution.set(None);
        self.conflict_explanation.close();
    }

    fn explain_conflict(self, direct: bool) {
        if self.busy() {
            return;
        }
        let (Some(context), Some(resolution)) = (
            self.context.get_untracked(),
            self.resolution.get_untracked(),
        ) else {
            return;
        };
        if !self
            .repository
            .with_untracked(|repo| repo.as_ref() == Some(&resolution.repo))
        {
            return;
        }
        let task = AiTask::Conflict {
            path: resolution.source.sides.path.clone(),
            repo_id: Some(resolution.repo.id.clone()),
        };
        if direct {
            self.conflict_explanation
                .explain(context, resolution.repo, task);
        } else {
            self.conflict_explanation
                .open(context, resolution.repo, task);
        }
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
        let answer = self
            .confirmations
            .alert()
            .title(nsh_core::t!("conflicts.discard.title"))
            .description(nsh_core::t!("conflicts.discard.description"))
            .cancel("keep", nsh_core::t!("conflicts.discard.keepEditing"))
            .destructive("discard", nsh_core::t!("conflicts.discard.confirm"))
            .show();
        crate::ui::spawn_for(self.owner, async move {
            let answer = answer.await;
            self.confirming.set(false);
            if request == self.resolution_request.get_untracked()
                && answer.is_ok_and(|answer| answer.action == Some("discard"))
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
        self.notice.set(write_progress(&action).into());
        let success = write_success(&action);
        let resolution_request = matches!(&action, Write::Resolve { .. })
            .then(|| self.resolution_request.get_untracked());
        let submitted_message = match &action {
            Write::Commit { message, amend, .. } => Some((message.clone(), amend.is_some())),
            Write::Stage(_)
            | Write::StageSnapshot(_)
            | Write::Unstage(_)
            | Write::Discard(_)
            | Write::Partial { .. }
            | Write::Resolve { .. }
            | Write::AbortMerge(_) => None,
        };
        let target = repository.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || write_repository(&target, action)).await;
            self.writing.set(false);
            if matches!(&result, Ok(Ok(Some(_))))
                && let Some((submitted, amend)) = submitted_message
            {
                if amend {
                    self.amend_drafts.update(|drafts| {
                        drafts.remove(&id);
                    });
                } else {
                    self.drafts.update(|drafts| {
                        if drafts.get(&id) == Some(&submitted) {
                            drafts.remove(&id);
                        }
                    });
                    self.prior_ai_drafts.update(|drafts| {
                        drafts.remove(&id);
                    });
                }
            }
            if !self.is_current(&id) {
                return;
            }
            match result {
                Ok(Ok(Some(sha))) => {
                    on_commit();
                    self.notice
                        .set(format!("{success} {}", sha.get(..7).unwrap_or(&sha)).into());
                }
                Ok(Ok(None)) => {
                    if resolution_request == Some(self.resolution_request.get_untracked()) {
                        self.close_resolution();
                    }
                    self.notice.set(success.into());
                }
                Ok(Err(error)) => {
                    self.show_write_error(resolution_request, crate::locale::error_message(&error))
                }
                Err(error) => self.show_write_error(resolution_request, error.to_string()),
            }
            self.refresh(Some(repository), false);
        });
    }

    fn abort_merge(self) {
        let Some((repo, target)) =
            self.repository
                .get_untracked()
                .zip(self.snapshot.with_untracked(|snapshot| {
                    snapshot
                        .as_ref()
                        .filter(|snapshot| snapshot.merging)
                        .map(|snapshot| snapshot.target.clone())
                }))
        else {
            return;
        };
        if self.busy() {
            return;
        }
        self.confirming.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let answer = self.confirmations.alert()
                .title("Abort merge?")
                .description("End this merge and restore its changes. Unrelated local changes are preserved.")
                .cancel("cancel", nsh_core::t!("common.cancel"))
                .destructive("abort", "Abort merge")
                .show()
                .await;
            self.confirming.set(false);
            if !self
                .repository
                .with_untracked(|current| current.as_ref() == Some(&repo))
            {
                return;
            }
            match answer {
                Ok(answer) if answer.action == Some("abort") => {
                    self.apply(Write::AbortMerge(target), || {});
                }
                Ok(_) => {}
                Err(error) => self.notice.set(error.to_string().into()),
            }
        });
    }

    fn continue_rebase(self, on_change: impl Fn() + 'static) {
        let Some((context, repo)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
        else {
            return;
        };
        if self.busy()
            || !self.snapshot.with_untracked(|snapshot| {
                snapshot.as_ref().is_some_and(|snapshot| {
                    snapshot.rebase_paused && snapshot.status.repo_id == repo.id
                })
            })
        {
            return;
        }
        self.writing.set(true);
        self.notice.set(nsh_core::t!("status.sync.rebasing").into());
        let target = repo.clone();
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                prepare_paused_rebase(&context, &target.workspace_id, &target.id)?
                    .continue_rebase(&context)
            })
            .await;
            self.writing.set(false);
            if !self
                .repository
                .with_untracked(|current| current.as_ref() == Some(&repo))
            {
                return;
            }
            let message = match result {
                Ok(Ok(result)) => match result.kind {
                    InteractiveRebaseKind::Clean | InteractiveRebaseKind::AlreadyUpToDate => {
                        "Rebase complete".into()
                    }
                    InteractiveRebaseKind::PausedForEdit => "Rebase paused at the next edit".into(),
                    InteractiveRebaseKind::Conflicts | InteractiveRebaseKind::AutoAborted => {
                        nsh_core::t!(
                            "branches.irebase.stopped",
                            files = result.conflicts.join(", ")
                        )
                    }
                },
                Ok(Err(error)) => crate::locale::error_message(&error),
                Err(error) => error.to_string(),
            };
            self.notice.set(message.into());
            self.refresh(Some(repo), true);
            on_change();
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

fn write_progress(write: &Write) -> &'static str {
    match write {
        Write::Stage(_) | Write::StageSnapshot(_) => "Staging changes…",
        Write::Unstage(_) => "Unstaging changes…",
        Write::Discard(_) => "Discarding changes…",
        Write::Partial { file, .. } if file.staged => "Unstaging patch…",
        Write::Partial { .. } => "Staging patch…",
        Write::Resolve { .. } => "Staging resolution…",
        Write::Commit { amend: Some(_), .. } => "Amending commit…",
        Write::Commit { .. } => "Creating commit…",
        Write::AbortMerge(_) => "Aborting merge…",
    }
}

fn write_success(write: &Write) -> &'static str {
    match write {
        Write::Stage(_) | Write::StageSnapshot(_) | Write::Unstage(_) | Write::Partial { .. } => {
            "Index updated"
        }
        Write::Discard(_) => "Changes discarded",
        Write::Resolve { .. } => "Conflict resolved",
        Write::Commit { amend: Some(_), .. } => "Amended commit",
        Write::Commit { .. } => "Created commit",
        Write::AbortMerge(_) => "Merge aborted",
    }
}

#[derive(Clone, PartialEq, Eq)]
struct AmendDraft {
    path: String,
    branch: String,
    head: String,
    message: String,
}

impl AmendDraft {
    fn matches(&self, repo: &RepoRef, snapshot: &Snapshot) -> bool {
        self.path == repo.path
            && snapshot.status.repo_id == repo.id
            && snapshot.status.branch == self.branch
            && snapshot.status.sha == self.head
    }
}

fn reconcile_file<'a>(
    path: &str,
    staged: bool,
    before: &[FileChange],
    after: &'a [FileChange],
) -> Option<&'a FileChange> {
    if let Some(file) = after
        .iter()
        .find(|file| file.path == path && file.staged == staged)
    {
        return Some(file);
    }
    if let Some(index) = before
        .iter()
        .position(|file| file.path == path && file.staged == staged)
    {
        let remaining: HashMap<_, _> = after
            .iter()
            .filter(|file| file.staged == staged)
            .map(|file| (file.path.as_str(), file))
            .collect();
        if let Some(next) = before[index + 1..]
            .iter()
            .chain(before[..index].iter().rev())
            .filter(|file| file.staged == staged)
            .find_map(|file| remaining.get(file.path.as_str()).copied())
        {
            return Some(next);
        }
    }
    after.iter().find(|file| file.path == path)
}
fn has_message(message: &str) -> bool {
    !message
        .trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
        .is_empty()
}

fn read_diff(
    repository: &RepoRef,
    file: &FileChange,
) -> Result<(DiffPreview, Option<PatchPreview>)> {
    let (preview, patch) = repository_changes::read_diff(repository, file)?;
    let patch = patch.filter(|patch| patch_matches_display(patch, &preview, file.staged));
    Ok((preview, patch))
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

fn patch_matches_display(patch: &PatchPreview, preview: &DiffPreview, staged: bool) -> bool {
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
    patch: &PatchPreview,
    staged: bool,
    range: DiffLineRange,
) -> Option<PatchSelection> {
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
            selection = Some(PatchSelection {
                token: patch.token.clone(),
                hunk,
                lines,
            });
        }
    }
    selection
}

fn advance(epoch: Signal<u64>) -> u64 {
    let request = epoch.get_untracked().wrapping_add(1);
    epoch.set(request);
    request
}

pub(crate) fn panel(
    changes: Changes,
    layout: crate::layout::Layout,
    on_commit: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    use crate::{chrome, layout::Divider};

    let after_rebase = on_commit.clone();
    let blame = crate::blame::Blame::new(changes.repository, changes.file);
    let preview_ready = computed(move || changes.preview.with(Option::is_some));
    let file_pane_height = signal(px(0.0));
    let has_conflicts = computed(move || {
        changes
            .with_current_snapshot(|snapshot| !snapshot.conflicts.is_empty())
            .unwrap_or(false)
    });
    let visible_rows = computed(move || {
        let reserved = if has_conflicts.get() { 212.0 } else { 84.0 };
        ((file_pane_height.get().0 - reserved) / FILE_ROW_HEIGHT)
            .floor()
            .max(2.0) as usize
    });

    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            view()
                .h(px(60.0))
                .flex_none()
                .app_class(crate::ui::glass_class(
                    "border-b border-workbench-divider bg-workbench-panel",
                    "border-b border-workbench-glass-border bg-workbench-glass-panel",
                ))
                .px_4()
                .flex_row()
                .gap_2()
                .items_center()
                .child(text(|| t!("app.workbench.changes")).app_class("text-[22px] font-semibold"))
                .child(dynamic(move || {
                    changes.change_count().map(|count| {
                        let label = if count == 1 {
                            t!("changes.panel.changeCount_one", count = count)
                        } else {
                            t!("changes.panel.changeCount_other", count = count)
                        };
                        changes_badge(label)
                    })
                }))
                .child(view().flex_1())
                .child(layout.navigator_button())
                .child(layout.focus_button(move || changes.repository.with(Option::is_some)))
                .child(
                    chrome::panel_action()
                        .child(chrome::icon(chrome::glyph::FILE, 14.0))
                        .child(text(|| t!("changes.action.stageAll")))
                        .disabled(move || changes.busy() || changes.file_count(false) == 0)
                        .on_press(move || changes.edit_index(false, None)),
                )
                .child(
                    chrome::panel_action()
                        .child(chrome::icon(chrome::glyph::DIFF, 14.0))
                        .child(text(|| t!("changes.action.unstageAll")))
                        .disabled(move || changes.busy() || changes.file_count(true) == 0)
                        .on_press(move || changes.edit_index(true, None)),
                )
                .child(change_actions(changes, after_rebase)),
        )
        .child(layout.panes(
            Divider::ChangesEditor,
            layout.panes(
                Divider::ChangesFiles,
                view()
                    .flex_1()
                    .min_h(px(0.0))
                    .on_layout(move |bounds: &Bounds<Points>| file_pane_height.set(bounds.size.height))
                    .app_class("bg-workbench-panel")
                    .child(scroll().flex_1().min_h(px(0.0)).child(
                        view().gap_2().p_2()
                            .child(dynamic(move || has_conflicts.get().then(|| conflicts_group(changes))))
                            .child(file_group(changes, false, visible_rows))
                            .child(file_group(changes, true, visible_rows)),
                    )),
                blame.pane(move || {
                    if changes.file.with(Option::is_none) {
                        return crate::workbench::empty_state(
                            "changes.panel.noFileSelected",
                            "changes.panel.noFileSelectedDescription",
                        )
                        .into_element();
                    }
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .min_w(px(0.0))
                        .app_class("bg-workbench-panel")
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .min_h(px(46.0))
                                .flex_none()
                                .app_class("border-b border-workbench-divider bg-workbench-panel")
                                .px_4()
                                .py(px(5.0))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(116.0))
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(chrome::icon(chrome::glyph::DIFF, 15.0))
                                        .child(text(move || changes.file.get().unwrap_or_default())
                                            .flex_1().min_w(px(0.0)).truncate()
                                            .app_class("text-sm font-semibold")),
                                )
                                .child(line_tools(changes))
                                .child(blame.button())
                                .child(dynamic(move || {
                                    preview_stats(changes).map(|(added, removed)| {
                                        view()
                                            .flex_none()
                                            .app_class("rounded-md border border-workbench-divider bg-popover px-2 py-0.5")
                                            .child(line_stats(added, removed))
                                    })
                                }))
                                .child(diff_modes(changes.split)),
                        )
                        .child(dynamic(move || {
                            changes.preview.with(|preview| {
                                let preview = preview.as_ref()?;
                                if preview.truncated {
                                    Some(text(|| t!("diff.preview.truncated"))
                                        .app_class("px-4 py-1 text-xs text-workbench-muted"))
                                } else if preview
                                    .diff
                                    .files
                                    .iter()
                                    .all(|file| file.hunks.is_empty())
                                    && !crate::image_diff::has_images(preview)
                                {
                                    Some(text(|| t!("diff.preview.noText"))
                                        .app_class("px-4 py-1 text-xs text-workbench-muted"))
                                } else {
                                    None
                                }
                            })
                        }))
                        .child(dynamic(move || {
                            preview_ready.get().then(|| crate::image_diff::with_preview(
                                changes.context,
                                changes.repository,
                                changes.file,
                                changes.preview,
                                move || partial_diff(changes),
                            ))
                        }))
                        .into_element()
                }),
            ),
            composer(changes, layout.focused, on_commit),
        ))
        .child(dynamic(move || {
            changes.resolution.get().map(|resolution| {
                if changes.conflict_explanation.active() {
                    conflict_preview_dialog(changes).into_element()
                } else {
                    resolution_dialog(changes, resolution).into_element()
                }
            })
        }))
        .child(changes.ignore_rules.dialogs(move || {
            changes.refresh(changes.repository.get_untracked(), true);
        }))
}

fn changes_badge(label: impl Into<SharedString>) -> impl IntoElement {
    text(label.into()).app_class(
        "shrink-0 rounded-md bg-muted px-2 py-0.5 text-xs font-medium text-workbench-ink",
    )
}

fn change_actions(changes: Changes, after_rebase: impl Fn() + Clone + 'static) -> impl IntoElement {
    use crate::chrome;

    let can_edit_selected = move |staged| {
        !changes.busy()
            && changes
                .selected
                .with(|selection| selection.as_ref().is_some_and(|file| file.staged == staged))
    };
    chrome::popup_menu()
        .trigger(
            chrome::panel_action()
                .child(text(|| t!("app.workbench.more")))
                .child(chrome::icon(chrome::glyph::CHEVRON, 12.0)),
        )
        .child(
            chrome::row_menu_item()
                .disabled(move || !can_edit_selected(false))
                .child(text(|| t!("changes.action.stage")))
                .on_select(move || changes.edit_selected_index(false)),
        )
        .child(
            chrome::row_menu_item()
                .disabled(move || !can_edit_selected(true))
                .child(text(|| t!("changes.action.unstage")))
                .on_select(move || changes.edit_selected_index(true)),
        )
        .child(
            chrome::row_menu_item()
                .destructive(true)
                .disabled(move || !can_edit_selected(false))
                .child(text(|| t!("changes.discard.menu")))
                .on_select(move || changes.discard_selected()),
        )
        .child(
            chrome::row_menu_item()
                .disabled(move || changes.busy())
                .child(text(|| t!("repo.gitignore.title")))
                .on_select(move || changes.ignore_rules.edit()),
        )
        .child(dynamic(move || {
            changes
                .with_current_snapshot(|snapshot| snapshot.merging)
                .unwrap_or(false)
                .then(|| {
                    chrome::row_menu_item()
                        .disabled(move || changes.busy())
                        .child(text(|| t!("conflicts.abortMerge")))
                        .on_select(move || changes.abort_merge())
                })
        }))
        .child(dynamic(move || {
            changes
                .with_current_snapshot(|snapshot| snapshot.rebase_paused)
                .unwrap_or(false)
                .then(|| {
                    let complete = after_rebase.clone();
                    chrome::row_menu_item()
                        .disabled(move || changes.busy())
                        .child(text(|| t!("branches.irebase.continue")))
                        .on_select(move || changes.continue_rebase(complete.clone()))
                })
        }))
}

fn diff_modes(split: Signal<bool>) -> impl IntoElement {
    view()
        .flex_none()
        .flex_row()
        .gap(px(2.0))
        .app_class(crate::ui::glass_class(
            "items-center rounded-md border border-workbench-divider bg-popover p-0.5",
            "items-center rounded-md border border-workbench-glass-border bg-workbench-glass-control p-0.5",
        ))
        .children(
            [
                (false, "app.workbench.unified"),
                (true, "app.workbench.sideBySide"),
            ]
            .map(|(side_by_side, label)| {
                crate::chrome::layout_toggle()
                    .h(px(25.0))
                    .px_2()
                    .selected(move || split.get() == side_by_side)
                    .child(text(move || t!(label)).app_class("text-xs font-medium"))
                    .on_press(move || split.set(side_by_side))
            }),
        )
}

fn preview_stats(changes: Changes) -> Option<(u32, u32)> {
    changes.preview.with(|preview| {
        let preview = preview.as_ref().filter(|preview| !preview.too_large)?;
        let stats = (preview.diff.total_additions, preview.diff.total_deletions);
        (stats != (0, 0)).then_some(stats)
    })
}

fn line_stats(added: u32, removed: u32) -> impl IntoElement {
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .child(
            text(format!("+{added}"))
                .app_class("font-mono text-xs font-medium text-green-700 dark:text-green-400"),
        )
        .child(
            text(format!("−{removed}"))
                .app_class("font-mono text-xs font-medium text-red-700 dark:text-red-400"),
        )
}

fn conflicts_group(changes: Changes) -> impl IntoElement {
    let selection: Signal<Option<SharedString>> = signal(None);
    view()
        .flex_none()
        .h(px(128.0))
        .min_h(px(0.0))
        .child(
            view()
                .flex_row()
                .justify_between()
                .items_center()
                .px_2()
                .child(text(|| nsh_core::t!("app.workbench.resolve")))
                .child(
                    button()
                        .app_class("cursor-pointer disabled:cursor-default")
                        .child(text(|| nsh_core::t!("conflicts.banner.resolve")))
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
                .item_class("cursor-pointer disabled:cursor-default")
                .accessibility_label(|| Some(nsh_core::t!("conflicts.fileListAria").into()))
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
    let mut controls = view().flex_row().flex_wrap().gap_2();
    for (label, content) in [
        ("conflicts.useOurs", sides.ours.clone()),
        ("conflicts.useTheirs", sides.theirs.clone()),
        ("conflicts.useBase", sides.base.clone()),
    ] {
        if let Some(content) = content {
            controls = controls.child(
                crate::ui::dialog_secondary()
                    .child(text(move || nsh_core::t!(label)))
                    .disabled(move || changes.busy())
                    .on_press(move || changes.resolution_text.set(content.clone())),
            );
        }
    }
    let cancel = resolution.source.clone();
    let escape = cancel.clone();
    let close_draft = cancel.clone();
    let font_size = crate::appearance::code_size();
    crate::ui::dialog()
        .label(|| nsh_core::t!("conflicts.resolveText"))
        .on_cancel(move || changes.cancel_resolution(&escape))
        .child(crate::ui::dialog_body(
            view()
                .size_full()
                .gap_3()
                .p_4()
                .child(crate::ui::dialog_heading(
                    nsh_core::t!("conflicts.resolvePath", path = sides.path),
                    move || changes.cancel_resolution(&close_draft),
                ))
                .child(
                    controls
                        .child(
                            crate::ui::dialog_secondary()
                                .child(text(|| t!("ai.preview.open")))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.explain_conflict(false)),
                        )
                        .child(
                            crate::ui::dialog_secondary()
                                .child(text(|| t!("conflicts.explainTitle")))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.explain_conflict(true)),
                        ),
                )
                .child(
                    input()
                        .multiline(true)
                        .app_class("font-mono rounded-md border border-input bg-popover p-2")
                        .text_size(font_size)
                        .label(|| nsh_core::t!("conflicts.editorAria"))
                        .readonly(move || changes.writing.get())
                        .value(changes.resolution_text)
                        .on_change(move |text: &str| changes.resolution_text.set(text.to_owned()))
                        .h(px(250.0)),
                )
                .child(dynamic(move || {
                    changes.resolution_error.get().map(crate::ui::dialog_error)
                }))
                .child(
                    crate::ui::dialog_actions()
                        .child(
                            crate::ui::dialog_secondary()
                                .child(text(|| nsh_core::t!("common.cancel")))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.cancel_resolution(&cancel)),
                        )
                        .child(
                            crate::ui::dialog_primary()
                                .child(text(|| nsh_core::t!("conflicts.markResolved")))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.save_resolution(resolution.clone())),
                        ),
                ),
            720.0,
        ))
}

fn conflict_preview_dialog(changes: Changes) -> impl IntoElement {
    let close = move || changes.conflict_explanation.close();
    crate::ui::titled_dialog(
        || t!("ai.preview.open"),
        close,
        800.0,
        |body| body.child(changes.conflict_explanation.prompt_dialog_panel()),
    )
}

fn partial_diff(changes: Changes) -> impl IntoElement {
    history_view::diff_panel(changes.file, changes.preview, changes.split)
        .indicators(DiffIndicators::Classic)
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
                            .app_class("cursor-pointer disabled:cursor-default")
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
            crate::chrome::panel_action()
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

const FILE_ROW_HEIGHT: f32 = 34.0;

fn file_group(changes: Changes, staged: bool, available_rows: Memo<usize>) -> impl IntoElement {
    use crate::chrome;

    let label = if staged {
        "changes.section.staged"
    } else {
        "changes.section.unstaged"
    };
    let empty = if staged {
        "changes.section.noStaged"
    } else {
        "changes.section.noUnstaged"
    };
    let count = computed(move || changes.file_count(staged));
    let expanded = signal(true);
    let other_count = computed(move || changes.file_count(!staged));
    view()
        .flex_none()
        .gap_1()
        .app_class(if staged {
            "border-t border-workbench-divider pt-2"
        } else {
            ""
        })
        .child(
            button()
                .app_class("cursor-pointer disabled:cursor-default h-8 w-full flex-row items-center gap-2 rounded-md px-2 hover:bg-accent focus-visible:outline-2 focus-visible:outline-workbench-outline")
                .expanded(move || Some(expanded.get()))
                .child(chrome::disclosure_icon(move || expanded.get(), 12.0))
                .child(text(move || t!(label)).app_class("text-sm font-semibold"))
                .child(dynamic(move || Some(changes_badge(count.get().to_string()))))
                .on_press(move || expanded.update(|open| *open = !*open)),
        )
        .child(dynamic(move || expanded.get().then(|| {
            tree()
                .item_class("cursor-pointer disabled:cursor-default h-[34px] justify-center rounded-md border border-transparent                             hover:bg-accent selected:border-workbench-outline selected:bg-workbench-selection                             selected:hover:bg-workbench-selection focus-visible:outline-2                             focus-visible:outline-workbench-outline focus-visible:outline-offset-[-2px]")
                .empty(text(move || t!(empty)).app_class("px-2 py-1 text-xs text-workbench-muted"))
                .accessibility_label(move || Some(t!(label).into()))
                .render_item(move |entry: &TreeEntry| changed_file_row(changes, entry, staged))
                .items(move || {
                    changes.with_current_snapshot(|snapshot| {
                        snapshot
                            .status
                            .files
                            .iter()
                            .filter(|file| file.staged == staged)
                            .map(|file| TreeItem::new(file.path.clone(), file.path.clone()))
                            .collect::<Vec<_>>()
                    }).unwrap_or_default()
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
                .h(move || {
                    let budget = available_rows.get();
                    let other = other_count.get().clamp(1, budget / 2);
                    px(count.get().clamp(1, budget - other) as f32 * FILE_ROW_HEIGHT)
                })
        })))
}

fn changed_file_row(changes: Changes, entry: &TreeEntry, staged: bool) -> AnyElement {
    use crate::chrome;

    let path = entry.id.clone();
    let check_path = path.clone();
    let accessible_path = path.clone();
    let stat_key = (staged, path.to_string());
    let discard_path = path.clone();
    let ignore_path = path.clone();
    let name = text(entry.label.clone())
        .flex_1()
        .min_w(px(0.0))
        .truncate()
        .app_class("text-[13px]");
    let row = view()
        .w_full()
        .min_w(px(0.0))
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .child(
            checkbox()
                .checked(staged)
                .disabled(move || changes.busy())
                .app_class("cursor-pointer disabled:cursor-default size-4 shrink-0 rounded-[4px] focus-visible:outline-2 focus-visible:outline-workbench-outline")
                .indicator_class("size-4 flex-row items-center justify-center rounded-[4px]                                   border border-input bg-popover checked:border-workbench-primary checked:bg-workbench-primary")
                .accessibility_label(move || Some(if staged {
                    t!("changes.fileSection.unstageFile", path = accessible_path)
                } else {
                    t!("changes.fileSection.stageFile", path = accessible_path)
                }.into()))
                .indicator(view().child(staged.then(|| {
                    chrome::icon(chrome::glyph::CHECK, 12.0).app_class("text-workbench-on-primary")
                })))
                .on_change(move |_: &bool| changes.edit_index(staged, Some(&check_path))),
        )
        .child(chrome::icon(chrome::glyph::FILE, 14.0))
        .child(name)
        .child(dynamic(move || {
            let selected = changes.selected.with(|file| {
                file.as_ref().is_some_and(|file| file.staged == staged && file.path == stat_key.1)
            });
            let stats = selected
                .then(|| preview_stats(changes))
                .flatten()
                .or_else(|| changes.line_counts.with(|counts| counts.get(&stat_key).copied()));
            stats.map(|(added, removed)| line_stats(added, removed))
        }));
    if staged {
        return row.into_element();
    }
    chrome::row_context_menu()
        .disabled(move || {
            changes.busy()
                || changes
                    .unstaged_file(&path)
                    .is_none_or(|file| file.kind == FileStatusKind::Renamed)
        })
        .trigger(row)
        .child(
            menu_item()
                .destructive(true)
                .app_class("cursor-pointer disabled:cursor-default rounded-sm px-2 py-1 text-destructive focus:bg-accent")
                .on_select(move || {
                    if let Some(file) = changes.unstaged_file(&discard_path) {
                        changes.discard_file(file);
                    }
                })
                .child(text(|| t!("changes.discard.menu"))),
        )
        .child(dynamic(move || {
            let path = ignore_path.clone();
            changes
                .unstaged_file(&path)
                .is_some_and(|file| {
                    file.kind == FileStatusKind::Untracked && file.path != ".gitignore"
                })
                .then(|| {
                    chrome::row_menu_item()
                        .on_select(move || changes.ignore_rules.ignore(path.to_string()))
                        .child(text(|| t!("changes.ignore.menu")))
                })
        }))
        .into_element()
}

const COMMIT_TYPES: [&str; 10] = [
    "feat", "fix", "chore", "docs", "style", "refactor", "perf", "test", "build", "ci",
];

fn replace_commit_prefix(message: &str, kind: &str) -> String {
    let prefix = message.bytes().take_while(u8::is_ascii_alphabetic).count();
    let body = if prefix == 0 {
        message
    } else {
        let after_name = &message[prefix..];
        let suffix = after_name
            .strip_prefix('(')
            .and_then(|scope| scope.split_once(')'))
            .map_or(after_name, |(_, suffix)| suffix);
        suffix.strip_prefix(':').map_or(message, |body| {
            body.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        })
    };
    format!("{kind}: {body}")
}

fn composer(
    changes: Changes,
    diff_focused: Signal<bool>,
    on_commit: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    use crate::chrome;

    let message = element_ref();
    let message_focused = signal(false);
    let submit_from_input = on_commit.clone();
    effect(move || {
        if message_focused.get() {
            let on_commit = submit_from_input.clone();
            on_key_with(
                "mod+enter",
                KeyOptions {
                    when: When::Always,
                    over_focused: OverFocused::Always,
                    ..Default::default()
                },
                move |_| {
                    if message_focused.get_untracked() && !diff_focused.get_untracked() {
                        changes.submit(on_commit.clone());
                    }
                },
            );
        }
    });
    view()
        .flex_1()
        .min_h(px(0.0))
        .min_w(px(0.0))
        .gap_1()
        .px_4()
        .py_2()
        .app_class("border-t border-workbench-divider bg-workbench-panel")
        .child(view().flex_row().items_center().flex_wrap().gap_2()
            .child(text(|| t!("changes.messageBox.ariaLabel")).app_class("text-xs font-medium"))
            .child(view().flex_1())
            .child(crate::ui::select(|| t!("app.workbench.commitType"), || None)
                .w(px(152.0))
                .disabled(move || changes.busy())
                .items(COMMIT_TYPES.map(|kind| nsh_base::SelectItem::new(kind, kind)).to_vec())
                .value(SelectValue::Controlled(None))
                .on_change(move |kind: &Option<SharedString>| {
                    if let Some(kind) = kind {
                        changes.set_draft(&replace_commit_prefix(&changes.draft(), kind));
                        message.focus();
                    }
                }))
            .child(
                chrome::panel_action()
                    .child(text(move || {
                        if changes.is_amending() {
                            t!("common.cancel")
                        } else {
                            t!("changes.messageBox.amend")
                        }
                    }))
                    .disabled(move || {
                        changes.busy()
                            || (!changes.is_amending()
                                && !changes.snapshot.with(|snapshot| {
                                    snapshot.as_ref().is_some_and(Snapshot::can_amend)
                                }))
                    })
                    .on_press(move || {
                        if changes.is_amending() {
                            changes.cancel_amend();
                        } else {
                            changes.prepare_amend(move || message.focus());
                        }
                    }),
            )
            .child(
                chrome::popup_menu()
                    .trigger(chrome::panel_action().disabled(move || !changes.can_suggest())
                        .child(chrome::icon(chrome::glyph::SPARKLES, 13.0))
                        .child(text(|| t!("changes.messageBox.generate"))))
                    .child(chrome::row_menu_item()
                        .child(text(|| t!("ai.preview.open")))
                        .on_select(move || changes.suggest(false)))
                    .child(chrome::row_menu_item()
                        .child(text(|| t!("ai.preview.direct")))
                        .on_select(move || changes.suggest(true))),
            )
            .child(dynamic(move || {
                changes.repository.with(|repo| repo.as_ref().is_some_and(|repo| {
                    changes.prior_ai_drafts.with(|drafts| drafts.contains_key(&repo.id))
                })).then(|| chrome::panel_action()
                    .child(text(|| t!("changes.messageBox.restoreDraft")))
                    .disabled(move || changes.busy() || changes.is_amending())
                    .on_press(move || { changes.restore_draft(); message.focus(); }))
            })),
        )
        .child(dynamic(move || {
            changes.amend_target_changed().then(|| {
                text(|| t!("changes.amend.targetChanged")).app_class("text-xs text-destructive")
            })
        }))
        .child(view().flex_1().min_h(px(0.0)).flex_row().items_center().gap_3()
            .child(input()
                .element_ref(&message)
                .on_focus(move || message_focused.set(true))
                .on_blur(move || message_focused.set(false))
                .multiline(true)
                .app_class("rounded-md border border-input bg-popover p-2.5 text-sm focus:border-workbench-outline")
                .label(|| t!("changes.messageBox.ariaLabel"))
                .placeholder(|| t!("changes.messageBox.placeholder"))
                .value(move || changes.draft())
                .readonly(move || changes.writing.get() && changes.is_amending())
                .on_change(move |draft: &str| changes.set_draft(draft))
                .flex_1()
                .min_w(px(0.0))
                .h_full())
            .child(chrome::primary_action()
                .h(px(41.0))
                .min_w(px(150.0))
                .px_4()
                .child(text(move || {
                    if changes.is_amending() {
                        t!("changes.messageBox.amendCommit")
                    } else if changes.with_current_snapshot(|snapshot| snapshot.merging).unwrap_or(false) {
                        t!("changes.action.commitMerge")
                    } else {
                        let count = changes.file_count(true);
                        match count {
                            0 => t!("changes.messageBox.commit"),
                            1 => t!("changes.messageBox.commitFiles_one", count = count),
                            _ => t!("changes.messageBox.commitFiles_other", count = count),
                        }
                    }
                }).app_class("text-sm font-semibold"))
                .disabled(move || !changes.can_submit())
                .on_press(move || changes.submit(on_commit.clone())),
            )
        )
        .child(dynamic(move || {
            changes.ai_message.active().then(|| {
                crate::ui::dialog()
                    .label(|| t!("changes.messageBox.generateTitle"))
                    .on_cancel(move || changes.ai_message.close())
                    .child(crate::ui::dialog_body(
                        view().p_4().gap_3()
                            .child(crate::ui::dialog_heading(|| t!("changes.messageBox.generateTitle"), move || changes.ai_message.close()))
                            .child(changes.ai_message.panel())
                            .child(dynamic(move || changes.ai_message.reply().map(|draft| {
                                crate::ui::dialog_primary().child(text(|| t!("changes.messageBox.useGenerated")))
                                    .disabled(move || !changes.can_suggest())
                                    .on_press(move || { changes.use_suggestion(&draft); message.focus(); })
                            }))),
                        620.0,
                    ))
            })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_change_selects_its_neighbor_in_the_same_group() {
        let change = |path: &str, staged| FileChange {
            path: path.to_owned(),
            old_path: None,
            kind: FileStatusKind::Modified,
            staged,
            additions: 1,
            deletions: 1,
        };
        let before = [change("a", false), change("b", false), change("a", true)];
        let after = [before[1].clone(), before[2].clone()];
        assert_eq!(reconcile_file("a", false, &before, &after), Some(&after[0]));
        assert_eq!(reconcile_file("a", true, &before, &after), Some(&after[1]));
        assert_eq!(
            reconcile_file("a", false, &before, &after[1..]),
            Some(&after[1])
        );
        assert_eq!(reconcile_file("renamed", false, &before, &after), None);
    }

    #[test]
    fn selecting_a_staged_line_uses_the_reversed_index_patch() {
        let patch = PatchPreview {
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

    #[test]
    fn adaptive_poll_interval_scales_with_scan_duration() {
        assert_eq!(
            poll_interval_for(Duration::from_millis(50), true),
            MIN_POLL_INTERVAL
        );
        assert_eq!(
            poll_interval_for(Duration::from_millis(50), false),
            MIN_POLL_INTERVAL
        );
        assert_eq!(
            poll_interval_for(Duration::from_secs(2), true),
            Duration::from_secs(16)
        );
        assert_eq!(
            poll_interval_for(Duration::from_secs(2), false),
            Duration::from_secs(40)
        );
        assert_eq!(
            poll_interval_for(Duration::from_secs(10), true),
            MAX_VISIBLE_POLL_INTERVAL
        );
        assert_eq!(
            poll_interval_for(Duration::from_secs(10), false),
            MAX_BACKGROUND_POLL_INTERVAL
        );
    }
}
