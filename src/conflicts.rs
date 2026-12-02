//! Repository-scoped merge state and the native conflict workspace.
use crate::{history::Repository, locale, repository::RepoView, status};
use gitwave_core::{
    application::use_cases::selected_repo_path,
    domain::{
        error::{AppError, Result},
        error_codes as codes,
    },
    infrastructure::git::conflict::{self, ConflictSides, TextConflict},
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{InputEvent, TextareaState},
    },
    *,
};
use std::{collections::HashMap, path::Path, time::Duration};

mod ai;
mod markup;
mod view;

pub use view::{banner, changes_banner};

const PANEL_CONTEXT: &str = "GitWaveConflictPanel";

actions!(conflicts, [DismissPanel]);

pub fn init(cx: &mut App) {
    ai::init(cx);
    let input = Some("GitWaveConflictPanel > Input");
    cx.bind_keys([
        KeyBinding::new("escape", DismissPanel, Some(PANEL_CONTEXT)),
        KeyBinding::new("escape", Unbind("input::Escape".into()), input),
        KeyBinding::new("tab", Unbind("input::IndentInline".into()), input),
        KeyBinding::new("shift-tab", Unbind("input::OutdentInline".into()), input),
    ]);
}

fn text(key: &str) -> &'static str {
    locale::conflicts(key)
}

#[derive(Default, PartialEq, Eq)]
struct Snapshot {
    merge: Option<MergeTarget>,
    files: Vec<String>,
}

impl Snapshot {
    fn active(&self) -> bool {
        self.merging() || !self.files.is_empty()
    }

    fn merging(&self) -> bool {
        self.merge.is_some()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct MergeTarget {
    head: Option<String>,
    incoming: Vec<u8>,
}

fn merge_target(repo_dir: &Path, head: Option<String>) -> Result<Option<MergeTarget>> {
    match std::fs::read(repo_dir.join("MERGE_HEAD")) {
        Ok(incoming) => Ok(Some(MergeTarget { head, incoming })),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(AppError::unknown_with(
            codes::git::GIT_ERROR,
            format!("read MERGE_HEAD: {error}"),
            &[("error", error.to_string())],
        )),
    }
}

fn seed(sides: &ConflictSides) -> &str {
    sides
        .working
        .as_deref()
        .or(sides.ours.as_deref())
        .or(sides.theirs.as_deref())
        .unwrap_or("")
}

struct Draft {
    source: TextConflict,
    edit: String,
}

struct Selected {
    path: String,
    source: Option<TextConflict>,
}

enum Write {
    Resolve {
        source: Box<TextConflict>,
        value: String,
    },
    Abort(MergeTarget),
}

impl Write {
    fn run(&self, target: &Repository) -> Result<()> {
        let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
        let repo = target.core.open_repo(&path)?;
        match self {
            Self::Resolve { source, value } => {
                conflict::resolve_text_conflict(&repo, source, value)
            }
            Self::Abort(expected) => {
                let head = repo
                    .head()
                    .ok()
                    .and_then(|head| head.target())
                    .map(|oid| oid.to_string());
                if merge_target(repo.path(), head)?.as_ref() != Some(expected) {
                    let message = locale::label(
                        "The merge changed before it could be aborted.",
                        "合并已变化，无法中止原合并。",
                    );
                    return Err(AppError::protocol_with(
                        codes::git::GIT_ERROR,
                        message,
                        &[("error", message.to_owned())],
                    ));
                }
                conflict::abort_merge_preserving_worktree(&repo)
            }
        }
    }
}

pub struct Panel {
    target: Repository,
    owner: WeakEntity<RepoView>,
    snapshot: Snapshot,
    poll: Option<Task<()>>,
    poll_read: Option<Task<()>>,
    file_request: u64,
    open: bool,
    loading: bool,
    busy: bool,
    explain_task: Option<Task<()>>,
    explanation: Option<SharedString>,
    region: usize,
    hunks: Vec<markup::Hunk>,
    markup_task: Option<Task<()>>,
    selected: Option<Selected>,
    drafts: HashMap<String, Draft>,
    resolved: Vec<String>,
    input: Option<Entity<TextareaState>>,
    panel_focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    banner_focus: FocusHandle,
    changes_focus: FocusHandle,
    error: Option<String>,
}

impl Panel {
    pub fn new(target: Repository, owner: WeakEntity<RepoView>, cx: &mut Context<Self>) -> Self {
        Self {
            target,
            owner,
            snapshot: Snapshot::default(),
            poll: None,
            poll_read: None,
            file_request: 0,
            open: false,
            loading: false,
            busy: false,
            explain_task: None,
            explanation: None,
            region: 0,
            hunks: Vec::new(),
            markup_task: None,
            selected: None,
            drafts: HashMap::new(),
            resolved: Vec::new(),
            input: None,
            panel_focus: cx.focus_handle(),
            return_focus: None,
            banner_focus: cx.focus_handle(),
            changes_focus: cx.focus_handle(),
            error: None,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                if this.update(cx, |view, cx| view.refresh(cx)).is_err() {
                    return;
                }
            }
        }));
        self.refresh(cx);
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.stash(cx);
        self.reset_view();
        self.open = false;
        self.return_focus = None;
        self.poll = None;
        self.poll_read = None;
        // Discard the view's snapshot on a tab switch, but keep draft source bytes for comparison.
        self.snapshot = Snapshot::default();
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open && self.snapshot.active()
    }

    pub fn has_unresolved(&self) -> bool {
        !self.snapshot.files.is_empty()
    }

    fn reset_view(&mut self) {
        self.file_request += 1;
        self.selected = None;
        self.loading = false;
        self.resolved.clear();
        self.error = None;
        self.region = 0;
        self.hunks.clear();
        self.markup_task = None;
        self.reset_explanation();
    }

    fn file_busy(&self) -> bool {
        self.busy || self.explain_task.is_some()
    }

    fn reset_explanation(&mut self) {
        self.explain_task = None;
        self.explanation = None;
    }

    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.poll_read = None;
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.poll.is_none() || self.poll_read.is_some() || self.busy {
            return;
        }
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            let head = repo
                .head()
                .ok()
                .and_then(|head| head.target())
                .map(|oid| oid.to_string());
            Ok::<_, AppError>(Snapshot {
                merge: merge_target(repo.path(), head)?,
                files: conflict::list_conflicts(&repo)?
                    .into_iter()
                    .map(|file| file.path)
                    .collect(),
            })
        });
        self.poll_read = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |view, cx| {
                view.poll_read = None;
                if let Ok(snapshot) = result
                    && snapshot != view.snapshot
                {
                    view.drafts.retain(|path, _| snapshot.files.contains(path));
                    if !snapshot.active() {
                        view.open = false;
                        view.reset_view();
                    } else if view
                        .selected
                        .as_ref()
                        .is_some_and(|file| !snapshot.files.contains(&file.path))
                    {
                        view.selected = None;
                        view.loading = false;
                        view.markup_task = None;
                        view.reset_explanation();
                    }
                    view.snapshot = snapshot;
                    cx.notify();
                }
            });
        }));
    }

    fn open(&mut self, return_focus: FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
        if !self.snapshot.active() || self.busy || self.open || window.has_active_dialog(cx) {
            return;
        }
        if self.input.is_none() {
            let input = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(false));
            cx.subscribe(&input, |panel, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    panel.refresh_markup(&input, cx);
                    cx.notify();
                }
            })
            .detach();
            self.input = Some(input);
        }
        self.open = true;
        self.return_focus = Some(return_focus);
        self.panel_focus.focus(window, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.reset_view();
        self.drafts.clear();
        if let Some(focus) = self.return_focus.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || window.has_active_dialog(cx) {
            return;
        }
        self.stash(cx);
        if self.drafts.is_empty() {
            self.close(window, cx);
            return;
        }
        view::confirm_close(cx.entity(), window, cx);
    }

    fn stash(&mut self, cx: &App) {
        if let Some((source, input)) = self
            .selected
            .as_ref()
            .and_then(|file| file.source.as_ref())
            .zip(self.input.as_ref())
        {
            let value = input.read(cx).value();
            if value.as_ref() == seed(&source.sides) {
                self.drafts.remove(&source.sides.path);
            } else {
                self.drafts.insert(
                    source.sides.path.clone(),
                    Draft {
                        source: source.clone(),
                        edit: value.to_string(),
                    },
                );
            }
        }
    }

    fn select(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open
            || self.file_busy()
            || !self.snapshot.files.contains(&path)
            || window.has_active_dialog(cx)
        {
            return;
        }
        self.stash(cx);
        self.file_request += 1;
        let request = self.file_request;
        self.selected = Some(Selected {
            path: path.clone(),
            source: None,
        });
        self.error = None;
        self.loading = true;
        self.region = 0;
        self.hunks.clear();
        self.markup_task = None;
        self.reset_explanation();
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            let root = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            conflict::read_text_conflict(&target.core.open_repo(&root)?, &path)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |view, window, cx| {
                if !view.open || view.file_request != request || view.selected.is_none() {
                    return;
                }
                view.loading = false;
                match result {
                    Ok(source) => {
                        let mut value = seed(&source.sides).to_owned();
                        if let Some(draft) = view.drafts.get(&source.sides.path) {
                            if draft.source == source {
                                value = draft.edit.clone();
                            } else {
                                view.drafts.remove(&source.sides.path);
                            }
                        }
                        if let Some(input) = view.input.clone() {
                            input.update(cx, |input, cx| input.set_value(value, window, cx));
                            view.refresh_markup(&input, cx);
                        }
                        if let Some(file) = &mut view.selected {
                            file.source = Some(source);
                        }
                    }
                    Err(error) => view.error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change_side(&mut self, ours: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((source, input)) = self
            .selected
            .as_ref()
            .and_then(|file| file.source.as_ref())
            .zip(self.input.as_ref())
        else {
            return;
        };
        if self.file_busy() || window.has_active_dialog(cx) {
            return;
        }
        let value = if ours {
            source.sides.ours.as_deref()
        } else {
            source.sides.theirs.as_deref()
        };
        let input = input.clone();
        input.update(cx, |input, cx| {
            input.set_value(value.unwrap_or_default(), window, cx)
        });
        self.refresh_markup(&input, cx);
        self.region = 0;
        cx.notify();
    }

    fn resolve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy() {
            return;
        }
        if let Some((source, input)) = self
            .selected
            .as_ref()
            .and_then(|file| file.source.as_ref())
            .zip(self.input.as_ref())
        {
            self.write(
                Write::Resolve {
                    source: Box::new(source.clone()),
                    value: input.read(cx).value().to_string(),
                },
                window,
                cx,
            );
        }
    }

    fn abort(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(merge) = self.snapshot.merge.clone() {
            self.write(Write::Abort(merge), window, cx);
        }
    }

    fn write(&mut self, op: Write, window: &mut Window, cx: &mut Context<Self>) {
        if self.poll.is_none()
            || self.file_busy()
            || window.has_active_dialog(cx)
            || !self
                .owner
                .update(cx, |view, cx| view.begin_conflict_write(cx))
                .unwrap_or(false)
        {
            return;
        }
        self.busy = true;
        self.poll_read = None;
        self.error = None;
        let target = self.target.clone();
        let owner = self.owner.clone();
        let resolved = match &op {
            Write::Resolve { source, .. } => Some(source.sides.path.clone()),
            Write::Abort(_) => None,
        };
        let task = cx
            .background_executor()
            .spawn(async move { op.run(&target) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = owner.update(cx, |view, cx| {
                view.finish_conflict_write(result.is_ok(), cx)
            });
            _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(()) if let Some(path) = resolved => {
                        view.drafts.remove(&path);
                        view.snapshot.files.retain(|current| current != &path);
                        view.selected = None;
                        view.loading = false;
                        view.reset_explanation();
                        view.resolved.push(path);
                        if !view.snapshot.active() {
                            view.open = false;
                        }
                    }
                    Ok(()) => {
                        view.drafts.clear();
                        view.snapshot = Snapshot::default();
                        view.open = false;
                        view.reset_view();
                    }
                    Err(error) => {
                        let message = locale::app_error(&error);
                        if view.is_open() {
                            view.error = Some(message);
                        } else if view.poll.is_some() {
                            status::notice(message, false, cx);
                        }
                    }
                }
                view.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh_markup(&mut self, input: &Entity<TextareaState>, cx: &mut Context<Self>) {
        let snapshot = input.read(cx).text().clone();
        let input = input.clone();
        self.markup_task = Some(cx.spawn(async move |panel, cx| {
            let background = cx.background_executor();
            background.timer(Duration::from_millis(24)).await;
            let (hunks, decorations) = background
                .spawn(async move { markup::parse(&snapshot.to_string()) })
                .await;
            _ = panel.update(cx, |panel, cx| {
                panel.markup_task = None;
                panel.hunks = hunks;
                input.update(cx, |input, cx| input.set_decorations(decorations, cx));
                cx.notify();
            });
        }));
    }
}
