use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use gitwave_core::application::{
    AppContext, branch_checkout::rebase::prepare_paused_rebase, use_cases::ai_preview::AiTask,
};
use gitwave_core::domain::{
    diff::DiffLineKind,
    error::{AppError, Result},
    error_codes::git::MERGE_TARGET_CHANGED,
    working_copy::{FileChange, FileStatusKind, WorkingCopy},
    workspace::{RepoRef, RepoStatus},
};
use gitwave_core::infrastructure::git::{
    conflict::{self, TextConflict},
    diff_preview::{self, DiffPreview},
    git2_adapter::open_local,
    interactive_rebase::{InteractiveRebaseKind, interactive_rebase_paused},
    partial,
    working_copy::{self, CommitTarget},
};
use nsh_base::{
    DiffHunk, DiffLineRange, DiffSide, SelectValue, TreeEntry, TreeItem, button, menu, menu_item,
    tree,
};
use nsh_core::{
    element::{KeyOptions, input, on_key_with},
    keymap::{OverFocused, When},
    prelude::*,
    t,
};

use crate::{ai_preview::AiPreview, history_view, operation_log::OperationLog};

#[derive(Clone, Copy)]
pub(crate) struct Changes {
    owner: Owner,
    confirmations: crate::confirmation::Confirmations,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    notice: Signal<SharedString>,
    log: OperationLog,
    visible: Signal<bool>,
    snapshot: Signal<Option<Snapshot>>,
    status_verified: Signal<bool>,
    file_selections: Stored<HashMap<String, (String, bool)>>,
    selected: Signal<Option<FileChange>>,
    file: Signal<Option<SharedString>>,
    preview: Signal<Option<DiffPreview>>,
    index_patch: Signal<Option<partial::Preview>>,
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

impl Changes {
    pub(crate) fn verified_change_count(self) -> Option<usize> {
        if self.status_verified.get() {
            self.change_count()
        } else {
            None
        }
    }

    pub(crate) fn change_count(self) -> Option<usize> {
        self.with_current_snapshot(|snapshot| {
            snapshot
                .status
                .files
                .iter()
                .map(|file| file.path.as_str())
                .chain(snapshot.conflicts.iter().map(String::as_str))
                .collect::<HashSet<_>>()
                .len()
        })
    }

    pub(crate) fn working_copy(self) -> Option<WorkingCopy> {
        self.with_current_snapshot(|snapshot| snapshot.status.clone())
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
        log: OperationLog,
        confirmations: crate::confirmation::Confirmations,
    ) -> Self {
        Self {
            owner: Owner::current(),
            confirmations,
            context,
            repository,
            notice,
            log,
            visible,
            snapshot: signal(None),
            status_verified: signal(false),
            file_selections: stored(HashMap::new()),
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
        }
        let Some(repository) = repository.filter(|repo| repo.status == RepoStatus::Active) else {
            self.refreshing.set(false);
            return;
        };
        self.refreshing.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let target = repository.clone();
            let result = blocking(move || read_status(&target)).await;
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
            if !matches!(&result, Ok(Ok(_))) {
                self.status_verified.set(false);
            }
            match result {
                Ok(Ok(snapshot)) => {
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
                    self.notice.set(error.to_string().into())
                }
                Err(error) if self.visible.get_untracked() => {
                    self.notice.set(error.to_string().into())
                }
                _ => {}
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
        self.notice.set(action.progress().into());
        let success = action.success();
        let operation = action.operation();
        let resolution_request = matches!(&action, Write::Resolve { .. })
            .then(|| self.resolution_request.get_untracked());
        let submitted_message = match &action {
            Write::Commit { message, amend, .. } => Some((message.clone(), amend.is_some())),
            Write::Stage(_)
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
            self.log
                .record(&repository, operation, matches!(&result, Ok(Ok(_))));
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
                Ok(Err(error)) => self.show_write_error(resolution_request, error.to_string()),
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
                Ok(Err(error)) => error.to_string(),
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
        amend: Option<(String, String)>,
    },
    AbortMerge(CommitTarget),
}

impl Write {
    fn operation(&self) -> &'static str {
        match self {
            Self::Stage(_) => "changes.action.stage",
            Self::Unstage(_) => "changes.action.unstage",
            Self::Partial { file, .. } if file.staged => "changes.partial.unstage",
            Self::Partial { .. } => "changes.partial.stage",
            Self::Discard(_) => "changes.action.discard",
            Self::Resolve { .. } => "conflicts.markResolved",
            Self::Commit { amend: Some(_), .. } => "changes.amend.confirm",
            Self::Commit { .. } => "changes.messageBox.commit",
            Self::AbortMerge(_) => "conflicts.abortMerge",
        }
    }

    fn progress(&self) -> &'static str {
        match self {
            Self::Stage(_) => "Staging changes…",
            Self::Unstage(_) => "Unstaging changes…",
            Self::Discard(_) => "Discarding changes…",
            Self::Partial { file, .. } if file.staged => "Unstaging patch…",
            Self::Partial { .. } => "Staging patch…",
            Self::Resolve { .. } => "Staging resolution…",
            Self::Commit { amend: Some(_), .. } => "Amending commit…",
            Self::Commit { .. } => "Creating commit…",
            Self::AbortMerge(_) => "Aborting merge…",
        }
    }

    fn success(&self) -> &'static str {
        match self {
            Self::Stage(_) | Self::Unstage(_) | Self::Partial { .. } => "Index updated",
            Self::Discard(_) => "Changes discarded",
            Self::Resolve { .. } => "Conflict resolved",
            Self::Commit { amend: Some(_), .. } => "Amended commit",
            Self::Commit { .. } => "Created commit",
            Self::AbortMerge(_) => "Merge aborted",
        }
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

#[derive(PartialEq, Eq)]
struct Snapshot {
    status: WorkingCopy,
    target: CommitTarget,
    conflicts: Vec<String>,
    merging: bool,
    rebase_paused: bool,
    can_commit: bool,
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

impl Snapshot {
    fn can_amend(&self) -> bool {
        self.can_commit
            && !self.merging
            && self.conflicts.is_empty()
            && self.status.head_message.is_some()
    }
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
        rebase_paused: interactive_rebase_paused(&repo),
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
        Write::Commit {
            message,
            expected,
            amend,
        } => if let Some((branch, head)) = amend {
            working_copy::amend_reviewed(&repo, &message, &branch, &head, &expected)
        } else {
            working_copy::commit_at(&repo, &message, &expected)
        }
        .map(Some),
        Write::AbortMerge(expected) => {
            if !conflict::is_merge_in_progress(&repo)
                || working_copy::commit_target(&repo)? != expected
            {
                return Err(AppError::version_conflict(
                    MERGE_TARGET_CHANGED,
                    "The merge changed. Review the refreshed state before aborting.",
                ));
            }
            conflict::abort_merge_preserving_worktree(&repo).map(|()| None)
        }
    }
}

fn advance(epoch: Signal<u64>) -> u64 {
    let request = epoch.get_untracked().wrapping_add(1);
    epoch.set(request);
    request
}

pub(crate) fn panel(
    changes: Changes,
    layout: crate::layout::Layout,
    branches: Signal<Vec<gitwave_core::domain::branch::BranchInfo>>,
    on_commit: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    use crate::layout::Divider;
    let after_rebase = on_commit.clone();
    let blame = crate::blame::Blame::new(changes.repository, changes.file);
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(
            view()
                .h(px(40.0))
                .flex_none()
                .bg(move || nsh_base::theme().popover)
                .border_b_1()
                .border_color(move || nsh_base::theme().border)
                .px_2()
                .flex_row()
                .gap_2()
                .items_center()
                .child(layout.navigator_button())
                .child(text(|| nsh_core::t!("app.workbench.changes")).app_class("font-semibold"))
                .child(dynamic(move || {
                    branches
                        .with(|branches| {
                            branches
                                .iter()
                                .find(|branch| branch.is_current)
                                .map(|branch| branch.name.clone())
                        })
                        .map(|name| {
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(crate::chrome::icon(crate::chrome::glyph::BRANCH, 12.0))
                                .child(text(name))
                        })
                }))
                .child(view().flex_1())
                .child(layout.focus_button(move || changes.repository.with(Option::is_some)))
                .child(dynamic(move || {
                    changes
                        .snapshot
                        .with(|snapshot| snapshot.as_ref().is_some_and(|snapshot| snapshot.merging))
                        .then(|| {
                            button()
                                .child(text(|| nsh_core::t!("conflicts.abortMerge")))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.abort_merge())
                        })
                }))
                .child(dynamic(move || {
                    changes
                        .snapshot
                        .with(|snapshot| {
                            snapshot
                                .as_ref()
                                .is_some_and(|snapshot| snapshot.rebase_paused)
                        })
                        .then(|| {
                            let complete = after_rebase.clone();
                            button()
                                .child(text(|| nsh_core::t!("branches.irebase.continue")))
                                .disabled(move || changes.busy())
                                .on_press(move || changes.continue_rebase(complete.clone()))
                        })
                })),
        )
        .child(
            layout.panes(
                Divider::ChangesFiles,
                layout.panes(
                    Divider::ChangesEditor,
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .child(dynamic(move || {
                            changes
                                .snapshot
                                .with(|snapshot| {
                                    snapshot
                                        .as_ref()
                                        .is_some_and(|snapshot| !snapshot.conflicts.is_empty())
                                })
                                .then(|| conflicts_group(changes))
                        }))
                        .child(file_group(changes, false))
                        .child(file_group(changes, true))
                        .child(
                            view().px_2().flex_row().justify_end().child(
                                button()
                                    .child(text(|| nsh_core::t!("repo.gitignore.title")))
                                    .disabled(move || changes.busy())
                                    .on_press(move || changes.ignore_rules.edit()),
                            ),
                        ),
                    composer(changes, on_commit),
                ),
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
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .h(px(40.0))
                                .flex_none()
                                .border_b_1()
                                .border_color(move || nsh_base::theme().border)
                                .bg(move || nsh_base::theme().popover)
                                .px_3()
                                .child(text(move || {
                                    changes.file.get().unwrap_or_else(|| {
                                        nsh_core::t!("app.workbench.displayDiff").into()
                                    })
                                }))
                                .child(line_tools(changes))
                                .child(blame.button())
                                .child(
                                    button()
                                        .child(text(move || {
                                            if changes.split.get() {
                                                nsh_core::t!("app.workbench.unified")
                                            } else {
                                                nsh_core::t!("app.workbench.sideBySide")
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
                                    Some(text(|| nsh_core::t!("diff.preview.truncated")))
                                } else if preview
                                    .diff
                                    .files
                                    .iter()
                                    .all(|file| file.hunks.is_empty())
                                    && !crate::image_diff::has_images(preview)
                                {
                                    Some(text(|| nsh_core::t!("diff.preview.noText")))
                                } else {
                                    None
                                }
                            })
                        }))
                        .child(crate::image_diff::with_preview(
                            changes.context,
                            changes.repository,
                            changes.file,
                            changes.preview,
                            move || partial_diff(changes),
                        ))
                        .into_element()
                }),
            ),
        )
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
                .child(text(|| nsh_core::t!("app.workbench.resolve")))
                .child(
                    button()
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
    let count = computed(move || {
        changes.snapshot.with(|snapshot| {
            snapshot.as_ref().map_or(0, |snapshot| {
                snapshot
                    .status
                    .files
                    .iter()
                    .filter(|file| file.staged == staged)
                    .count()
            })
        })
    });
    let action = if staged {
        "changes.action.unstage"
    } else {
        "changes.action.stage"
    };
    view()
        .flex_1()
        .min_h(px(0.0))
        .border_b_1().border_color(move || nsh_base::theme().border)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(38.0))
                .px_2()
                .child(text(move || {
                    let title = t!(label);
                    let total = count.get();
                    t!("changes.fileSection.titleWithCount", title = title, total = total)
                }).app_class("font-semibold text-muted-foreground"))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(dynamic(move || (count.get() > 0).then(|| {
                            crate::chrome::panel_action()
                                .child(text(move || t!(action)))
                                .disabled(move || {
                                    changes.busy()
                                        || !changes.selected.with(|selection| {
                                            selection
                                                .as_ref()
                                                .is_some_and(|file| file.staged == staged)
                                        })
                                })
                                .on_press(move || changes.edit_index(staged, false))
                        })))
                        .child(
                            crate::chrome::primary_action()
                                .child(text(move || if staged { t!("changes.action.unstageAll") } else { t!("changes.action.stageAll") }))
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
                            (!staged && count.get() > 0).then(|| {
                                button()
                                    .child(text(|| nsh_core::t!("changes.action.discard")))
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
                .item_class("h-7 justify-center rounded-sm px-2 hover:bg-accent selected:bg-row-selection selected:hover:bg-row-selection")
                .empty(text(move || t!(empty)).app_class("px-2 py-1 text-muted-foreground"))
                .accessibility_label(move || Some(t!(label).into()))
                .render_item(move |entry: &TreeEntry| changed_file_row(changes, entry, staged))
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

fn changed_file_row(changes: Changes, entry: &TreeEntry, staged: bool) -> AnyElement {
    let name = text(entry.label.clone());
    if staged {
        return name.into_element();
    }
    let path = entry.id.clone();
    let discard_path = path.clone();
    let ignore_path = path.clone();
    crate::chrome::row_context_menu()
        .disabled(move || {
            changes.busy()
                || changes
                    .unstaged_file(&path)
                    .is_none_or(|file| file.kind == FileStatusKind::Renamed)
        })
        .trigger(view().w_full().child(name))
        .child(
            menu_item()
                .destructive(true)
                .app_class("rounded-sm px-2 py-1 text-destructive focus:bg-accent")
                .on_select(move || {
                    if let Some(file) = changes.unstaged_file(&discard_path) {
                        changes.discard_file(file);
                    }
                })
                .child(text(|| nsh_core::t!("changes.discard.menu"))),
        )
        .child(dynamic(move || {
            let path = ignore_path.clone();
            changes
                .unstaged_file(&path)
                .is_some_and(|file| {
                    file.kind == FileStatusKind::Untracked && file.path != ".gitignore"
                })
                .then(|| {
                    crate::chrome::row_menu_item()
                        .on_select(move || changes.ignore_rules.ignore(path.to_string()))
                        .child(text(|| nsh_core::t!("changes.ignore.menu")))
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

fn composer(changes: Changes, on_commit: impl Fn() + Clone + 'static) -> impl IntoElement {
    let font_size = crate::appearance::code_size();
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
                    if message_focused.get_untracked() {
                        changes.submit(on_commit.clone());
                    }
                },
            );
        }
    });
    view()
        .flex_1()
        .gap_2()
        .p_2()
        .child(crate::ui::select(|| t!("app.workbench.commitType"), || None)
            .w(px(175.0))
            .disabled(move || changes.busy())
            .items(COMMIT_TYPES.map(|kind| nsh_base::SelectItem::new(kind, kind)).to_vec())
            .value(SelectValue::Controlled(None))
            .on_change(move |kind: &Option<SharedString>| {
                if let Some(kind) = kind {
                    changes.set_draft(&replace_commit_prefix(&changes.draft(), kind));
                    message.focus();
                }
            }))
        .child(dynamic(move || {
            changes.amend_target_changed().then(|| {
                text(|| nsh_core::t!("changes.amend.targetChanged"))
            })
        }))
        .child(
            input()
                .element_ref(&message)
                .on_focus(move || message_focused.set(true))
                .on_blur(move || message_focused.set(false))
                .multiline(true)
                .app_class("font-mono rounded-md border border-input bg-popover p-2.5 focus:border-ring")
                .text_size(font_size)
                .label(|| nsh_core::t!("changes.messageBox.ariaLabel"))
                .placeholder(|| t!("changes.messageBox.placeholder"))
                .value(move || changes.draft())
                .readonly(move || changes.writing.get() && changes.is_amending())
                .on_change(move |draft: &str| changes.set_draft(draft))
                .flex_1(),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    crate::chrome::primary_action()
                        .child(text(move || {
                            if changes.is_amending() {
                                t!("changes.messageBox.amendCommit")
                            } else if changes.snapshot.with(|snapshot| {
                                snapshot.as_ref().is_some_and(|snapshot| snapshot.merging)
                            }) {
                                t!("changes.action.commitMerge")
                            } else {
                                t!("changes.messageBox.commit")
                            }
                        }))
                        .disabled(move || !changes.can_submit())
                        .on_press(move || changes.submit(on_commit.clone())),
                )
                .child(
                    crate::chrome::panel_action()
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
                    menu()
                        .trigger(crate::chrome::panel_action().disabled(move || !changes.can_suggest()).child(text(|| t!("changes.messageBox.generate"))))
                        .popup_class("rounded-md border border-border bg-popover p-1 text-popover-foreground shadow-md")
                        .child(menu_item().app_class("rounded-sm px-2 py-1 focus:bg-accent focus:text-accent-foreground")
                            .child(text(|| t!("ai.preview.open")))
                            .on_select(move || changes.suggest(false)))
                        .child(menu_item().app_class("rounded-sm px-2 py-1 focus:bg-accent focus:text-accent-foreground")
                            .child(text(|| t!("ai.preview.direct")))
                            .on_select(move || changes.suggest(true))),
                )
                .child(dynamic(move || {
                    changes.repository.with(|repo| repo.as_ref().is_some_and(|repo| {
                        changes.prior_ai_drafts.with(|drafts| drafts.contains_key(&repo.id))
                    })).then(|| button()
                        .child(text(|| t!("changes.messageBox.restoreDraft")))
                        .disabled(move || changes.busy() || changes.is_amending())
                        .on_press(move || { changes.restore_draft(); message.focus(); }))
                })),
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
