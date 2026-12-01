//! Native navigation and working copy for one pinned Workspace repository.
use crate::{
    composer, conflicts,
    diff::{self, LoadedPatch, Patch},
    discard, file_context,
    file_selection::FileGroup,
    history::{History, Repository, ref_delete::Confirmation},
    locale::{self, changes as text},
    pull_dialog, push_dialog,
    split::{self, Divider, Layout},
    status::{self, SyncKind},
    ui,
};
use gitwave_core::{
    application::{
        branch_checkout::{
            CheckoutChoice, CheckoutOutcome, CheckoutPlan, CheckoutStash, checkout_clean,
            checkout_dirty,
            commit_rewrite::{CommitRewritePlan, rewrite_prepared},
            merge::MergePlan,
            rebase::{
                InteractiveRebasePlan, PausedRebasePlan, prepare_paused_rebase, prepare_rebase,
            },
            reset::{ResetOutcome, ResetPlan, reset_prepared},
        },
        branch_delete::HistoryRemoteDeletePlan,
        sync_ops,
        use_cases::{
            DiffPreviewRequest, commit, discard_changes, fetch, ignore_path, pull, push,
            save_stash, selected_repo_path, stage_files, unstage_files, update_stash,
        },
    },
    domain::{
        error::AppError,
        error_codes::git::{DELETE_REMOTE_CHANGED, SYNC_CANCELLED},
        stash::{StashAction, StashEntry},
        working_copy::{FileChange, FileStatusKind, WorkingCopy},
    },
    infrastructure::{
        external_tools,
        git::{
            credentials::{CredentialStorageOutcome, InlineAuth, drain_storage_outcome},
            interactive_rebase::{
                InteractiveRebaseKind, InteractiveRebaseResult, InteractiveRebaseTodo,
                interactive_rebase_paused,
            },
            merge::{MergeKind, MergeResult},
            rebase::{RebaseKind, RebaseResult},
            remote::{PullOptions, PushRequest, list_remote_details, list_remotes},
            working_copy,
        },
    },
};
use gpui_kit::{
    base::{Button, ElementExt},
    component::{WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};
use std::{
    cell::Cell,
    collections::{HashSet, VecDeque},
    future::{Future, poll_fn},
    path::Path,
    pin::pin,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    task::Poll,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    History,
    Changes,
}
impl Mode {
    fn id(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Changes => "Changes",
        }
    }

    fn label(self) -> &'static str {
        locale::workbench(match self {
            Self::History => "history",
            Self::Changes => "changes",
        })
    }
}

fn merge_notice(result: &MergeResult, branch: &str) -> (String, bool) {
    if !result.conflicts.is_empty() {
        let count = result.conflicts.len().to_string();
        let paths = result.conflicts.join(", ");
        return (
            locale::branch_message(
                "merge.withConflicts",
                &[("name", branch), ("n", &count), ("files", &paths)],
            ),
            false,
        );
    }
    let kind = match result.kind {
        MergeKind::FastForward => "fast forward",
        MergeKind::AlreadyUpToDate => "already up to date",
        MergeKind::ThreeWay => "three way",
    };
    (
        locale::branch_message("merge.success", &[("name", branch), ("kind", kind)]),
        true,
    )
}

fn rebase_result_notice(
    result: &InteractiveRebaseResult,
    upstream: Option<&str>,
) -> (String, bool) {
    match result.kind {
        InteractiveRebaseKind::AutoAborted => {
            (locale::branches("irebase.autoAborted").into(), false)
        }
        InteractiveRebaseKind::PausedForEdit => (
            upstream.map_or_else(
                || locale::branches("irebase.stillPaused").to_owned(),
                |name| locale::branches("irebase.paused").replace("{{name}}", name),
            ),
            true,
        ),
        InteractiveRebaseKind::Conflicts => (
            locale::branches("irebase.continueConflicts")
                .replace("{{files}}", &result.conflicts.join(", ")),
            false,
        ),
        kind => {
            let kind = if kind == InteractiveRebaseKind::AlreadyUpToDate {
                "already up to date"
            } else {
                "clean"
            };
            let message = upstream.map_or_else(
                || locale::branches("irebase.continued").to_owned(),
                |name| locale::branches("irebase.done").replace("{{name}}", name),
            );
            (message.replace("{{kind}}", kind), true)
        }
    }
}

fn regular_rebase_notice(result: &RebaseResult, upstream: &str) -> (String, bool) {
    let kind = match result.kind {
        RebaseKind::Conflicts => {
            let key = if result.conflicts.is_empty() {
                "rebase.hitConflictsPlain"
            } else {
                "rebase.hitConflicts"
            };
            return (
                locale::branches(key)
                    .replace("{{name}}", upstream)
                    .replace("{{files}}", &result.conflicts.join(", ")),
                false,
            );
        }
        RebaseKind::AlreadyUpToDate => "already up to date",
        RebaseKind::FastForward => "fast forward",
        RebaseKind::Clean => "clean",
    };
    (
        locale::branches("rebase.success")
            .replace("{{name}}", upstream)
            .replace("{{kind}}", kind),
        true,
    )
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Selection {
    path: String,
    staged: bool,
}
impl From<&FileChange> for Selection {
    fn from(file: &FileChange) -> Self {
        Self {
            path: file.path.clone(),
            staged: file.staged,
        }
    }
}

// Follow the original selection reconciliation when a file moves or disappears.
fn reconcile(
    selected: &Selection,
    before: &[FileChange],
    after: &[FileChange],
) -> Option<Selection> {
    if after
        .iter()
        .any(|f| f.staged == selected.staged && f.path == selected.path)
    {
        return Some(selected.clone());
    }
    let remaining: HashSet<_> = after
        .iter()
        .filter(|f| f.staged == selected.staged)
        .map(|f| f.path.as_str())
        .collect();
    if let Some(i) = before
        .iter()
        .position(|f| f.path == selected.path && f.staged == selected.staged)
        && let Some(next) = before[i + 1..]
            .iter()
            .chain(before[..i].iter().rev())
            .find(|f| f.staged == selected.staged && remaining.contains(f.path.as_str()))
    {
        return Some(next.into());
    }
    after
        .iter()
        .find(|f| f.path == selected.path)
        .map(Into::into)
}

#[derive(Default, PartialEq, Eq)]
enum IndexWrite {
    #[default]
    Idle,
    Writing,
    Refreshing,
}

#[derive(Clone)]
struct AmendTarget {
    branch: String,
    head: String,
}

impl AmendTarget {
    fn matches(&self, status: &WorkingCopy) -> bool {
        self.branch == status.branch && self.head == status.sha
    }
}

#[derive(Clone, Copy)]
enum FetchSource {
    Toolbar,
    RemoteMenu,
    Refresh,
}

#[derive(Clone)]
enum SyncRequest {
    Fetch {
        remote: Option<String>,
        source: FetchSource,
    },
    Pull(pull_dialog::Request),
    Push(push_dialog::Request),
    BranchPush(push_dialog::Request),
    DeleteRemote {
        plan: Arc<HistoryRemoteDeletePlan>,
        name: String,
        dialog: WeakEntity<Confirmation>,
    },
}

impl SyncRequest {
    fn is_remote_menu_fetch(&self) -> bool {
        matches!(
            self,
            Self::Fetch {
                source: FetchSource::RemoteMenu,
                ..
            }
        )
    }

    fn kind(&self) -> SyncKind {
        match self {
            Self::Fetch { .. } => SyncKind::Fetch,
            Self::Pull(_) => SyncKind::Pull,
            Self::Push(_) | Self::BranchPush(_) | Self::DeleteRemote { .. } => SyncKind::Push,
        }
    }

    fn delete_dialog(&self) -> Option<&WeakEntity<Confirmation>> {
        match self {
            Self::DeleteRemote { dialog, .. } => Some(dialog),
            _ => None,
        }
    }

    fn operation(&self) -> &'static str {
        if self.delete_dialog().is_some() {
            locale::branches("deleteRemote.title")
        } else {
            locale::sync(self.kind().operation())
        }
    }

    fn with_remote(&self, remote: String) -> Self {
        match self {
            Self::Fetch { source, .. } => Self::Fetch {
                remote: Some(remote),
                source: *source,
            },
            Self::Pull(request) => Self::Pull(pull_dialog::Request {
                remote,
                ..request.clone()
            }),
            Self::Push(request) => Self::Push(push_dialog::Request {
                remote,
                ..request.clone()
            }),
            Self::BranchPush(_) | Self::DeleteRemote { .. } => self.clone(),
        }
    }

    fn progress(&self) -> SharedString {
        match self {
            Self::Fetch {
                source: FetchSource::Refresh,
                ..
            } => locale::sync("refreshing").into(),
            Self::Fetch { .. } => locale::sync("fetching").into(),
            Self::Pull(_) => locale::sync("pulling").into(),
            Self::DeleteRemote { .. } => locale::sync("remoteOp").into(),
            Self::Push(request) | Self::BranchPush(request) => locale::sync("pushing")
                .replace("{{remote}}", &request.remote)
                .into(),
        }
    }

    fn success(&self, skipped_tags: &[String]) -> String {
        match self {
            Self::Fetch {
                source: FetchSource::Refresh,
                ..
            } => locale::sync("refreshed").to_owned(),
            Self::Fetch {
                remote: Some(remote),
                source: FetchSource::RemoteMenu,
            } => locale::remotes("fetched").replace("{{name}}", remote),
            Self::Fetch { .. } => locale::sync("fetched").to_owned(),
            Self::DeleteRemote { name, .. } => {
                locale::branch_message("deleteRemote.deleted", &[("name", name)])
            }
            Self::Pull(request) => locale::sync("pulled").replace("{{remote}}", &request.remote),
            Self::BranchPush(request) => locale::branch_message(
                "push.done",
                &[("name", &request.branch), ("remote", &request.remote)],
            ),
            Self::Push(request) if skipped_tags.is_empty() => {
                locale::sync("pushed").replace("{{remote}}", &request.remote)
            }
            Self::Push(request) => locale::sync("pushedSkipped")
                .replace("{{remote}}", &request.remote)
                .replace("{{tags}}", &skipped_tags.join(", ")),
        }
    }
}

enum SyncDialog {
    Error(String),
    Credentials { remote: String, origin: String },
}

pub struct RepoView {
    target: Repository,
    label: String,
    history: Entity<History>,
    conflicts: Entity<conflicts::Panel>,
    branches: Entity<crate::branch_panel::Panel>,
    stashes: Entity<crate::stash_panel::Panel>,
    tags: Entity<crate::tag_panel::Panel>,
    worktrees: Entity<crate::worktree_panel::Panel>,
    submodules: Entity<crate::submodule_panel::Panel>,
    remotes: Entity<crate::remotes::Panel>,
    reflog: Entity<crate::reflog_panel::Panel>,
    health: Option<Entity<crate::health::Panel>>,
    layout: Entity<Layout>,
    mode: Mode,
    status: Option<WorkingCopy>,
    rebase_pause: Option<Result<Arc<PausedRebasePlan>, AppError>>,
    status_error: Option<String>,
    refreshing: bool,
    refresh_after_activation: bool,
    status_request: u64,
    index_write: IndexWrite,
    pending_index_edits: VecDeque<(bool, Vec<String>)>,
    write_error: Option<String>,
    draft: Option<composer::Draft>,
    generating_message: bool,
    message_request: u64,
    previous_message: Option<String>,
    amend_target: Option<AmendTarget>,
    last_commit: Option<String>,
    poll: Option<Task<()>>,
    groups: [FileGroup; 2],
    discard_menu: discard::MenuFocus,
    file_context: Option<file_context::Menu>,
    gitignore_focus: FocusHandle,
    file_count: usize,
    selected: Option<Selection>,
    patch: Option<Arc<Patch>>,
    patch_task: Option<Task<()>>,
    patch_error: Option<String>,
    patch_request: u64,
    loading_patch: bool,
    side_by_side: bool,
    blame: Option<crate::blame::Session>,
}

impl RepoView {
    pub fn render_workbench_menu(&self, cx: &App) -> Option<AnyElement> {
        if let Some(menu) = self.tags.read(cx).render_menu(self.tags.downgrade()) {
            return Some(menu);
        }
        if let Some(menu) = self
            .remotes
            .read(cx)
            .render_menu(self.remotes.downgrade(), cx)
        {
            return Some(menu);
        }
        let can_write = self.can_save_stash(cx);
        let branch_menu = || {
            self.branches.read(cx).render_menu(
                self.branches.downgrade(),
                can_write,
                self.is_rebase_paused(),
            )
        };
        if self.shows_history() {
            self.history
                .read(cx)
                .render_commit_menu(
                    self.history.downgrade(),
                    can_write && self.branches.read(cx).checkout_idle(),
                    self.is_rebase_paused(),
                )
                .or_else(branch_menu)
        } else {
            branch_menu()
        }
    }

    pub(crate) fn branch_panel(&self) -> Entity<crate::branch_panel::Panel> {
        self.branches.clone()
    }

    pub(crate) fn shows_history(&self) -> bool {
        self.mode == Mode::History && self.is_active()
    }

    pub(crate) fn clear_history_menu(&mut self, cx: &mut Context<Self>) {
        self.history
            .update(cx, |history, cx| history.clear_commit_menu(cx));
    }

    pub(crate) fn clear_sidebar_menus(&mut self, cx: &mut Context<Self>) {
        self.clear_file_context(cx);
        self.branches.update(cx, |panel, cx| panel.clear_menu(cx));
        self.tags.update(cx, |panel, cx| panel.clear_menu(cx));
        self.clear_remote_menu(cx);
    }

    pub(crate) fn clear_remote_menu(&self, cx: &mut App) {
        self.remotes.update(cx, |panel, cx| panel.clear_menu(cx));
    }

    pub(crate) fn refresh_remote_config(&mut self, refresh_refs: bool, cx: &mut Context<Self>) {
        if self.is_active() {
            if refresh_refs {
                self.history.update(cx, |history, cx| history.refresh(cx));
                self.branches.update(cx, |panel, cx| panel.refresh(cx));
            }
            self.status_request += 1;
            self.refreshing = false;
            self.refresh(cx);
        }
    }

    pub fn new(
        target: Repository,
        label: String,
        layout: Entity<Layout>,
        branch_disclosure: Entity<crate::branch_panel::Disclosure>,
        workbench: WeakEntity<crate::Workbench>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&layout, |_, _, cx| cx.notify()).detach();
        let owner = cx.weak_entity();
        let history = cx.new(|cx| History::new(target.clone(), layout.clone(), owner.clone(), cx));
        let branches = cx.new(|cx| {
            crate::branch_panel::Panel::new(target.clone(), owner.clone(), branch_disclosure, cx)
        });
        let stashes = cx.new(|_| crate::stash_panel::Panel::new(target.clone(), owner.clone()));
        let tags = cx.new(|cx| {
            crate::tag_panel::Panel::new(target.clone(), owner.clone(), history.clone(), cx)
        });
        let worktrees =
            cx.new(|_| crate::worktree_panel::Panel::new(target.clone(), workbench, owner.clone()));
        let submodules =
            cx.new(|_| crate::submodule_panel::Panel::new(target.clone(), owner.clone()));
        let remotes = cx.new(|_| crate::remotes::Panel::new(target.clone(), owner.clone()));
        let reflog = cx.new(|_| crate::reflog_panel::Panel::new(target.clone(), owner.clone()));
        let conflicts = cx.new(|cx| conflicts::Panel::new(target.clone(), owner, cx));
        cx.observe(&conflicts, |_, _, cx| cx.notify()).detach();
        Self {
            target,
            label,
            history,
            branches,
            stashes,
            tags,
            worktrees,
            submodules,
            remotes,
            reflog,
            conflicts,
            health: None,
            layout,
            mode: Mode::History,
            status: None,
            rebase_pause: None,
            refreshing: false,
            refresh_after_activation: false,
            status_request: 0,
            index_write: IndexWrite::Idle,
            pending_index_edits: VecDeque::new(),
            write_error: None,
            draft: None,
            generating_message: false,
            message_request: 0,
            previous_message: None,
            amend_target: None,
            last_commit: None,
            poll: None,
            groups: Default::default(),
            discard_menu: discard::MenuFocus::new(cx),
            file_context: None,
            gitignore_focus: cx.focus_handle(),
            file_count: 0,
            status_error: None,
            selected: None,
            patch: None,
            patch_task: None,
            patch_error: None,
            patch_request: 0,
            loading_patch: false,
            side_by_side: false,
            blame: None,
        }
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.file_context = None;
        self.poll = None;
        self.release_image_patch();
        self.conflicts.update(cx, |panel, cx| panel.deactivate(cx));
        self.branches.update(cx, |panel, cx| panel.deactivate(cx));
        self.stashes.update(cx, |panel, cx| panel.deactivate(cx));
        self.tags.update(cx, |panel, cx| panel.deactivate(cx));
        self.worktrees.update(cx, |panel, _| panel.deactivate());
        self.submodules.update(cx, |panel, cx| panel.deactivate(cx));
        self.reflog.update(cx, |panel, cx| panel.deactivate(cx));
        self.clear_remote_menu(cx);
        if let Some(panel) = &self.health {
            panel.update(cx, |p, cx| p.deactivate(cx));
        }
        self.history.update(cx, |v, cx| {
            v.show_image_previews(false, cx);
            v.reset_inspector(cx);
        });
        cx.notify();
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.conflicts.update(cx, |panel, cx| panel.activate(cx));
        self.branches.update(cx, |panel, cx| panel.activate(cx));
        self.stashes.update(cx, |panel, cx| panel.activate(cx));
        self.tags.update(cx, |panel, cx| panel.activate(cx));
        self.worktrees.update(cx, |panel, cx| panel.activate(cx));
        self.submodules.update(cx, |panel, cx| panel.activate(cx));
        self.reflog.update(cx, |panel, cx| panel.activate(cx));
        if let Some(panel) = &self.health {
            panel.update(cx, |p, cx| p.activate(cx));
        }
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                if this.update(cx, |v, cx| v.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
        self.history.update(cx, |v, cx| {
            v.show_image_previews(self.mode == Mode::History, cx)
        });
        if std::mem::take(&mut self.refresh_after_activation) {
            self.workspace_refreshed(cx);
        } else {
            self.refresh(cx);
        }
    }

    pub(crate) fn open_file_manager(&self, cx: &mut Context<Self>) {
        let Some(target) = self.active_target() else {
            return;
        };
        let task = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)
                .map_err(|error| locale::app_error(&error))?;
            external_tools::open_in_file_manager(Path::new(&path))
        });
        cx.spawn(async move |view, cx| {
            if let Err(error) = task.await {
                _ = view.update(cx, |repo, cx| {
                    if repo.is_active() {
                        status::notice(error, false, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn refresh_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace_refreshed(cx);
        if !self.start_sync(
            SyncRequest::Fetch {
                remote: None,
                source: FetchSource::Refresh,
            },
            None,
            window,
            cx,
        ) {
            status::notice(locale::sync("refreshed"), true, cx);
        }
    }

    pub fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_sync(
            SyncRequest::Fetch {
                remote: None,
                source: FetchSource::Toolbar,
            },
            None,
            window,
            cx,
        );
    }

    pub(crate) fn fetch_remote(
        &mut self,
        remote: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_sync(
            SyncRequest::Fetch {
                remote: Some(remote),
                source: FetchSource::RemoteMenu,
            },
            None,
            window,
            cx,
        );
    }

    pub fn tracking_counts(&self) -> Option<(u32, u32)> {
        self.status
            .as_ref()
            .filter(|copy| copy.branch != "(detached)")
            .map(|copy| (copy.ahead, copy.behind))
    }

    pub fn can_create_branch(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|copy| branch_create_target(&copy.branch, &copy.sha).is_some())
    }

    pub fn new_branch_tip(&self) -> Option<(String, String)> {
        let copy = self.status.as_ref()?;
        branch_create_target(&copy.branch, &copy.sha)
    }

    pub fn can_describe_pr(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|copy| copy.head_message.is_some())
    }

    pub fn can_sync_branch(&self) -> bool {
        self.poll.is_some()
            && self.tracking_counts().is_some()
            && self.index_write != IndexWrite::Writing
    }

    pub fn can_stash(&self, cx: &App) -> bool {
        self.poll.is_some()
            && self
                .status
                .as_ref()
                .is_some_and(|copy| !copy.files.is_empty())
            && !self.conflicts.read(cx).has_unresolved()
    }

    pub fn can_save_stash(&self, cx: &App) -> bool {
        self.poll.is_some() && self.can_start_index_write() && !status::is_sync_busy(cx)
    }

    pub fn start_stash(
        &mut self,
        message: Option<String>,
        include_untracked: bool,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<String, AppError>>> {
        if !self.can_save_stash(cx) || !status::begin_local_write(locale::sync("savingStash"), cx) {
            return None;
        }
        self.begin_write();
        self.write_error = None;
        cx.notify();
        let target = self.target.clone();
        Some(cx.background_executor().spawn(async move {
            save_stash(
                &target.core,
                &target.workspace,
                Some(&target.repo),
                message,
                include_untracked,
            )
        }))
    }

    pub fn finish_stash(&mut self, saved: bool, cx: &mut Context<Self>) -> bool {
        status::end_sync(cx);
        if saved {
            status::notice(text("stash", "saved"), true, cx);
            self.stashes.update(cx, |panel, cx| panel.refresh(cx));
            if let Some(panel) = &self.health {
                panel.update(cx, |panel, cx| panel.invalidate(cx));
            }
        }
        self.refresh_after_write(cx);
        self.poll.is_some()
    }

    pub fn start_stash_action(
        &mut self,
        entry: StashEntry,
        action: StashAction,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<(), AppError>>> {
        if !self.can_save_stash(cx) {
            return None;
        }
        self.begin_write();
        self.write_error = None;
        cx.notify();
        let target = self.target.clone();
        Some(cx.background_executor().spawn(async move {
            update_stash(
                &target.core,
                &target.workspace,
                &target.repo,
                &entry,
                action,
            )
        }))
    }

    pub fn finish_stash_action(&mut self, cx: &mut Context<Self>) {
        self.history.update(cx, |history, cx| history.reload(cx));
        if let Some(panel) = &self.health {
            panel.update(cx, |panel, cx| panel.invalidate(cx));
        }
        self.refresh_after_write(cx);
    }

    pub(crate) fn checkout(
        &mut self,
        plan: CheckoutPlan,
        requested: String,
        choice: Option<CheckoutChoice>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_save_stash(cx) {
            return false;
        }
        if !status::begin_local_write(locale::sync("checkingOut"), cx) {
            return false;
        }
        self.begin_write();
        self.write_error = None;
        let detached = plan.is_detached();
        let target = self.target.clone();
        let stash_message =
            locale::branches("checkout.stashMessage").replace("{{name}}", plan.local_name());
        let task = cx.background_executor().spawn(async move {
            match choice {
                Some(choice) => checkout_dirty(&target.core, &plan, choice, &stash_message),
                None => checkout_clean(&target.core, &plan).map(|branch| CheckoutOutcome {
                    branch,
                    stash: CheckoutStash::None,
                }),
            }
        });
        cx.spawn(async move |owner, cx| {
            let result = task.await;
            _ = owner.update(cx, |view, cx| {
                status::end_sync(cx);
                view.branches
                    .update(cx, |panel, cx| panel.finish_checkout(cx));
                view.history.update(cx, |history, cx| {
                    if detached {
                        history.refresh(cx);
                    } else {
                        history.reload(cx);
                    }
                });
                if let Some(panel) = &view.health {
                    panel.update(cx, |panel, cx| panel.invalidate(cx));
                }
                if detached {
                    let operation = locale::commit_message("menu", "checkoutCommit");
                    if result
                        .as_ref()
                        .is_ok_and(|outcome| matches!(outcome.stash, CheckoutStash::Kept(_)))
                    {
                        status::record_partial(&view.target, &view.label, operation, cx);
                    } else {
                        status::record(&view.target, &view.label, operation, result.is_ok(), cx);
                    }
                }
                match result {
                    Ok(CheckoutOutcome { branch, stash }) => {
                        let (key, success) = match stash {
                            CheckoutStash::Reapplied => ("checkout.withStash", true),
                            CheckoutStash::Kept(_)
                                if matches!(choice, Some(CheckoutChoice::Discard)) =>
                            {
                                ("checkout.discardBackupKept", false)
                            }
                            CheckoutStash::Kept(_) => ("checkout.stashFailed", false),
                            _ if branch.created => ("checkout.createdFromRemote", true),
                            _ => ("checkout.success", true),
                        };
                        let message = locale::branches(key)
                            .replace("{{name}}", &branch.local_name)
                            .replace("{{remote}}", &requested);
                        if !detached || view.is_active() {
                            status::notice(message, success, cx);
                        }
                        view.branches.update(cx, |panel, cx| {
                            if detached {
                                panel.refresh(cx);
                            } else {
                                panel.reveal_checkout(branch.local_name, cx);
                            }
                        });
                    }
                    Err(error) if !detached || view.is_active() => {
                        status::notice(locale::app_error(&error), false, cx);
                    }
                    Err(_) => {}
                }
                view.stashes.update(cx, |panel, cx| panel.refresh(cx));
                view.refresh_after_write(cx);
            });
        })
        .detach();
        cx.notify();
        true
    }

    pub(crate) fn start_history_reset(
        &mut self,
        plan: Arc<ResetPlan>,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<ResetOutcome, AppError>>> {
        if !self.shows_history()
            || !self.can_save_stash(cx)
            || !status::begin_local_write(locale::label("Resetting branch…", "正在重置分支…"), cx)
        {
            return None;
        }
        self.begin_write();
        self.write_error = None;
        cx.notify();
        let target = self.target.clone();
        Some(
            cx.background_executor()
                .spawn(async move { reset_prepared(&target.core, &plan) }),
        )
    }

    pub(crate) fn finish_history_reset(
        &mut self,
        result: &Result<ResetOutcome, AppError>,
        short: &str,
        cx: &mut Context<Self>,
    ) {
        status::end_sync(cx);
        let operation = locale::label("Reset branch", "重置分支");
        let success = locale::reflog("branchReset").replace("{{oid}}", short);
        let (message, succeeded) = match result {
            Ok(ResetOutcome::Complete) => {
                status::record(&self.target, &self.label, operation, true, cx);
                (success, true)
            }
            Ok(ResetOutcome::BackupKept(error)) => {
                status::record_partial(&self.target, &self.label, operation, cx);
                let backup = locale::label("Recovery stash retained.", "已保留恢复用的 stash。");
                (
                    format!("{success}. {backup} {}", locale::app_error(error)),
                    false,
                )
            }
            Err(error) => {
                status::record(&self.target, &self.label, operation, false, cx);
                (locale::app_error(error), false)
            }
        };
        if self.is_active() {
            status::notice(message, succeeded, cx);
        }
        self.refresh_commit_rewrite(cx);
    }

    pub(crate) fn start_history_rewrite(
        &mut self,
        plan: Arc<CommitRewritePlan>,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<String, AppError>>> {
        if !self.shows_history() || !self.can_save_stash(cx) || !status::begin_quiet_write(cx) {
            return None;
        }
        self.begin_write();
        self.write_error = None;
        cx.notify();
        let target = self.target.clone();
        Some(
            cx.background_executor()
                .spawn(async move { rewrite_prepared(&target.core, &plan) }),
        )
    }

    pub(crate) fn finish_history_rewrite(
        &mut self,
        result: &Result<String, AppError>,
        success: String,
        cx: &mut Context<Self>,
    ) {
        status::end_sync(cx);
        if self.is_active() {
            let message = match result {
                Ok(_) => success,
                Err(error) => locale::app_error(error),
            };
            status::notice(message, result.is_ok(), cx);
        }
        self.refresh_commit_rewrite(cx);
    }

    fn refresh_commit_rewrite(&mut self, cx: &mut Context<Self>) {
        self.history.update(cx, |history, cx| history.refresh(cx));
        self.branches.update(cx, |panel, cx| panel.refresh(cx));
        self.stashes.update(cx, |panel, cx| panel.refresh(cx));
        if let Some(panel) = &self.health {
            panel.update(cx, |panel, cx| panel.invalidate(cx));
        }
        self.refresh_after_write(cx);
    }

    pub(crate) fn working_copy_change_count(&self) -> usize {
        self.status.as_ref().map_or(0, |status| status.files.len())
    }

    pub(crate) fn displayed_branch(&self) -> Option<(String, String)> {
        let copy = self.status.as_ref()?;
        Some((copy.branch.clone(), copy.sha.clone()))
    }

    pub(crate) fn is_rebase_paused(&self) -> bool {
        self.rebase_pause.is_some()
    }

    fn begin_branch_write(
        &mut self,
        progress: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_save_stash(cx) {
            return false;
        }
        let started = match progress {
            Some(progress) => status::begin_local_write(progress, cx),
            None => status::begin_quiet_write(cx),
        };
        if !started {
            return false;
        }
        self.begin_write();
        self.write_error = None;
        cx.notify();
        true
    }

    pub(crate) fn merge_branch(
        &mut self,
        plan: Arc<MergePlan>,
        branch: String,
        no_ff: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_rebase_paused() || !self.begin_branch_write(Some(locale::sync("merging")), cx) {
            return false;
        }
        let target = self.target.clone();
        let task = cx
            .background_executor()
            .spawn(async move { plan.execute(&target.core, no_ff) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            cx.update(status::end_sync);
            _ = this.update(cx, |view, cx| {
                if view.is_active() {
                    let (message, success) = match &result {
                        Ok(result) => merge_notice(result, &branch),
                        Err(error) => (locale::app_error(error), false),
                    };
                    status::notice(message, success, cx);
                }
                view.conflicts.update(cx, |panel, cx| panel.reload(cx));
                view.refresh_commit_rewrite(cx);
            });
        })
        .detach();
        true
    }

    pub(crate) fn rebase_onto(
        &mut self,
        upstream: String,
        upstream_tip: String,
        cx: &mut Context<Self>,
    ) {
        let Some(copy) = &self.status else { return };
        if self.is_rebase_paused() || !self.can_save_stash(cx) {
            return;
        }
        let dirty = copy.files.len();
        if dirty > 0 {
            let key = if dirty == 1 {
                "switch.dirtyDescription_one"
            } else {
                "switch.dirtyDescription_other"
            };
            status::notice(
                locale::branches(key).replace("{{count}}", &dirty.to_string()),
                false,
                cx,
            );
            return;
        }
        let current = (copy.branch.clone(), copy.sha.clone());
        if !self.begin_branch_write(None, cx) {
            return;
        }
        let target = self.target.clone();
        let requested = upstream.clone();
        let task = cx.background_executor().spawn(async move {
            prepare_rebase(
                &target.core,
                &target.workspace,
                &target.repo,
                (&current.0, &current.1),
                (&requested, &upstream_tip),
            )?
            .execute(&target.core)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |view, cx| {
                status::end_sync(cx);
                if view.is_active() {
                    let notice = match result {
                        Ok(result) => regular_rebase_notice(&result, &upstream),
                        Err(error) => (locale::app_error(&error), false),
                    };
                    status::notice(notice.0, notice.1, cx);
                }
                view.refresh_commit_rewrite(cx);
            });
        })
        .detach();
    }

    pub(crate) fn start_interactive_rebase(
        &mut self,
        plan: Arc<InteractiveRebasePlan>,
        todos: Vec<InteractiveRebaseTodo>,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<InteractiveRebaseResult, AppError>>> {
        if self.is_rebase_paused() || !self.begin_branch_write(None, cx) {
            return None;
        }
        let target = self.target.clone();
        Some(
            cx.background_executor()
                .spawn(async move { plan.execute(&target.core, &todos) }),
        )
    }

    pub(crate) fn finish_interactive_rebase(
        &mut self,
        result: &Result<InteractiveRebaseResult, AppError>,
        upstream: &str,
        cx: &mut Context<Self>,
    ) {
        status::end_sync(cx);
        let (message, success) = match result {
            Ok(result) => rebase_result_notice(result, Some(upstream)),
            Err(error) => (locale::app_error(error), false),
        };
        if self.is_active() {
            status::notice(message, success, cx);
        }
        self.refresh_commit_rewrite(cx);
    }

    fn run_rebase_pause(
        &mut self,
        plan: Arc<PausedRebasePlan>,
        discard: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.begin_branch_write(None, cx) {
            return;
        }
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            if discard {
                plan.discard(&target.core).map(|()| None)
            } else {
                plan.continue_rebase(&target.core).map(Some)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |view, cx| {
                status::end_sync(cx);
                let (message, success) = match result {
                    Ok(Some(result)) => {
                        view.rebase_pause = None;
                        rebase_result_notice(&result, None)
                    }
                    Ok(None) => {
                        view.rebase_pause = None;
                        (locale::branches("irebase.pauseCleared").to_owned(), true)
                    }
                    Err(error) => (locale::app_error(&error), false),
                };
                if view.is_active() {
                    status::notice(message, success, cx);
                }
                view.refresh_commit_rewrite(cx);
            });
        })
        .detach();
    }

    pub(crate) fn render_rebase_controls(
        &self,
        owner: Entity<Self>,
        cx: &App,
    ) -> Option<AnyElement> {
        if !self.is_active() {
            return None;
        }
        let pause = self.rebase_pause.as_ref()?;
        let plan = pause.as_ref().ok().cloned();
        let resume_plan = plan.clone();
        let error = pause.as_ref().err().map(locale::app_error);
        let enabled = plan.is_some() && self.can_save_stash(cx);
        let resume = owner.clone();
        Some(
            div()
                .id("interactive-rebase-pause")
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(crate::palette::border()))
                .child(locale::conflicts("rebasePaused"))
                .child(ui::primary(
                    cx,
                    ui::button(
                        cx,
                        locale::branches("irebase.continue"),
                        enabled,
                        move |_, window, cx| {
                            if let Some(plan) = &resume_plan
                                && !window.has_active_dialog(cx)
                            {
                                resume.update(cx, |view, cx| {
                                    view.run_rebase_pause(plan.clone(), false, cx)
                                });
                            }
                        },
                    ),
                ))
                .child(ui::button(
                    cx,
                    locale::branches("irebase.discardPause"),
                    enabled,
                    move |_, window, cx| {
                        if let Some(plan) = &plan
                            && !window.has_active_dialog(cx)
                        {
                            owner.update(cx, |view, cx| {
                                view.run_rebase_pause(plan.clone(), true, cx)
                            });
                        }
                    },
                ))
                .when_some(error, |controls, error| {
                    controls.child(div().text_color(rgb(0xc23d43)).child(error))
                })
                .into_any_element(),
        )
    }

    pub(crate) fn open_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let branch = self
            .status
            .as_ref()
            .and_then(|copy| match copy.branch.as_str() {
                "(detached)" | "(unborn)" => None,
                name => Some(name.to_owned()),
            });
        crate::worktree_dialog::open(self.target.clone(), branch, cx.weak_entity(), window, cx);
    }

    pub(crate) fn refresh_branches(&mut self, cx: &mut Context<Self>) {
        self.branches.update(cx, |panel, cx| panel.refresh(cx));
    }

    pub(crate) fn note_worktree_created(&mut self, cx: &mut Context<Self>) {
        self.refresh_branches(cx);
        self.worktrees.update(cx, |panel, cx| panel.refresh(cx));
    }

    pub(crate) fn refresh_tags(&mut self, cx: &mut Context<Self>) {
        self.tags.update(cx, |panel, cx| panel.refresh(cx));
    }

    pub(crate) fn note_tags_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_tags(cx);
        // Reload even when this repository is not on screen, so a delete that
        // finishes after a switch does not leave the old tag on the graph.
        self.history.update(cx, |history, cx| history.reload(cx));
    }

    pub(crate) fn note_submodule_changed(&mut self, cx: &mut Context<Self>) {
        self.submodules.update(cx, |panel, cx| panel.refresh(cx));
        self.refresh(cx);
    }

    pub(crate) fn checkout_branch(&self) -> Option<String> {
        self.status
            .as_ref()
            .and_then(|copy| match copy.branch.as_str() {
                "" | "(detached)" | "(unborn)" => None,
                name => Some(name.to_owned()),
            })
    }

    pub(crate) fn note_reflog_changed(&mut self, cx: &mut Context<Self>) {
        self.reflog.update(cx, |panel, cx| panel.refresh(cx));
        self.refresh_branches(cx);
        if let Some(panel) = &self.health {
            panel.update(cx, |panel, cx| panel.invalidate(cx));
        }
        self.history.update(cx, |history, cx| history.reload(cx));
        self.refresh(cx);
    }

    pub(crate) fn note_lfs_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
    }

    pub fn open_pull(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_sync_branch() || status::is_sync_busy(cx) || window.has_active_dialog(cx) {
            return;
        }
        if let Some(copy) = self
            .status
            .as_ref()
            .filter(|copy| copy.branch != "(detached)")
        {
            let owner = cx.weak_entity();
            pull_dialog::open(
                self.target.clone(),
                copy,
                window,
                cx,
                move |request, window, cx| {
                    _ = owner.update(cx, |repo, cx| {
                        repo.start_sync(SyncRequest::Pull(request), None, window, cx);
                    });
                },
            );
        }
    }

    pub fn open_push(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_sync_branch() || status::is_sync_busy(cx) || window.has_active_dialog(cx) {
            return;
        }
        if let Some(copy) = self.status.as_ref() {
            let owner = cx.weak_entity();
            push_dialog::open(
                self.target.clone(),
                copy,
                window,
                cx,
                move |request, window, cx| {
                    _ = owner.update(cx, |repo, cx| {
                        repo.start_sync(SyncRequest::Push(request), None, window, cx);
                    });
                },
            );
        }
    }

    pub(crate) fn start_history_remote_delete(
        &mut self,
        plan: Arc<HistoryRemoteDeletePlan>,
        name: String,
        dialog: WeakEntity<Confirmation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_sync(
            SyncRequest::DeleteRemote { plan, name, dialog },
            None,
            window,
            cx,
        );
    }

    pub(crate) fn start_branch_push(
        &mut self,
        request: push_dialog::Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_sync(SyncRequest::BranchPush(request), None, window, cx);
    }

    fn start_sync(
        &mut self,
        request: SyncRequest,
        auth: Option<InlineAuth>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let kind = request.kind();
        let permitted = match request.delete_dialog() {
            Some(dialog) => {
                self.shows_history()
                    && self.can_save_stash(cx)
                    && (auth.is_none()
                        || dialog
                            .upgrade()
                            .is_some_and(|dialog| dialog.read(cx).is_open()))
            }
            None if matches!(request, SyncRequest::BranchPush(_)) => {
                self.can_save_stash(cx) && !window.has_active_dialog(cx)
            }
            None => {
                self.poll.is_some()
                    && !window.has_active_dialog(cx)
                    && (kind == SyncKind::Fetch || self.can_sync_branch())
            }
        };
        if !permitted {
            return false;
        }
        let Some(cancel) = status::begin_sync(request.progress(), cx) else {
            return false;
        };
        if kind == SyncKind::Pull {
            self.begin_write();
            cx.notify();
        }
        let refresh = matches!(
            request,
            SyncRequest::Fetch {
                source: FetchSource::Refresh,
                ..
            }
        );
        let can_prompt = crate::fetch_auth::allow_prompt(auth.is_some(), refresh);
        let worker_request = request.clone();
        let target = self.target.clone();
        let guard = sync_ops::register(&target.workspace, &cancel);
        let worker_flag = cancel.clone();
        let executor = cx.background_executor();
        let timeout = executor.timer(sync_ops::SYNC_OP_TIMEOUT);
        let task = executor.spawn(async move {
            let _guard = guard;
            let result = match worker_request {
                SyncRequest::Fetch { remote, .. } => fetch(
                    &target.core,
                    &target.workspace,
                    Some(&target.repo),
                    remote,
                    None,
                    Some(worker_flag),
                    auth,
                    "gpui-fetch",
                )
                .map(|()| Vec::new()),
                SyncRequest::Pull(request) => pull(
                    &target.core,
                    &target.workspace,
                    Some(&target.repo),
                    Some(request.remote),
                    PullOptions {
                        branch: Some(request.branch),
                        rebase: request.rebase,
                        stash: request.stash,
                        expected_destination: Some(request.destination),
                    },
                    None,
                    Some(worker_flag),
                    auth,
                    "gpui-pull",
                )
                .map(|()| Vec::new()),
                SyncRequest::Push(request) | SyncRequest::BranchPush(request) => push(
                    &target.core,
                    &target.workspace,
                    Some(&target.repo),
                    Some(request.remote),
                    PushRequest {
                        tags: request.tags,
                        force: request.force,
                        branch: Some(request.branch),
                        confirmed: Some(request.confirmed),
                        destination: request.destination,
                    },
                    None,
                    Some(worker_flag),
                    auth,
                    "gpui-push",
                )
                .map(|outcome| outcome.skipped_tags),
                SyncRequest::DeleteRemote { plan, .. } => plan
                    .execute(&target.core, Some(worker_flag), auth.as_ref())
                    .map(|()| Vec::new()),
            };
            (result, drain_storage_outcome())
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut task = pin!(task);
            let mut timeout = pin!(timeout);
            let settled = poll_fn(|poll_cx| {
                if let Poll::Ready(result) = task.as_mut().poll(poll_cx) {
                    return Poll::Ready(Some(result));
                }
                if timeout.as_mut().poll(poll_cx).is_ready() {
                    cancel.store(true, Ordering::Relaxed);
                    return Poll::Ready(None);
                }
                Poll::Pending
            })
            .await;
            let (result, storage, timed_out) = match settled {
                Some((result, storage)) => (result, storage, false),
                None if request.delete_dialog().is_some() => {
                    // The server may have accepted the deletion before the
                    // timer fired. Keep confirmation disabled until it settles.
                    let (result, storage) = task.as_mut().await;
                    (result, storage, false)
                }
                None => (Err(sync_ops::timeout_error(kind.operation())), None, true),
            };
            let close_confirmation = result.is_ok()
                || result
                    .as_ref()
                    .is_err_and(|error| error.code() == DELETE_REMOTE_CHANGED);
            let dialog = this
                .update(cx, |view, cx| {
                    if refresh {
                        if !timed_out {
                            view.workspace_refreshed(cx);
                        }
                    } else if !timed_out {
                        view.refresh_after_sync(kind, cx);
                    }
                    view.finish_sync(&request, result, storage, can_prompt, cx)
                })
                .ok()
                .flatten();
            if close_confirmation && let Some(confirmation) = request.delete_dialog() {
                _ = confirmation.update_in(cx, |dialog, window, cx| {
                    dialog.close_after_remote_delete(window, cx)
                });
            }
            if let Some(dialog) = dialog {
                let owner = this.clone();
                // Preserve the focus of any dialog opened while the sync was running.
                cx.spawn(async move |cx| {
                    while owner
                        .update_in(cx, |view, window, cx| {
                            view.present_sync_dialog(&request, &dialog, window, cx)
                        })
                        .unwrap_or(false)
                    {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(150))
                            .await;
                    }
                })
                .detach();
            }
            if timed_out {
                // A remote earlier in the same batch may have changed refs.
                // Refresh the original target when libgit2 actually returns.
                _ = task.await;
                _ = this.update(cx, |view, cx| {
                    if refresh {
                        view.workspace_refreshed(cx);
                    } else {
                        view.refresh_after_sync(kind, cx);
                    }
                });
            }
        })
        .detach();
        true
    }

    fn finish_sync(
        &self,
        request: &SyncRequest,
        result: Result<Vec<String>, AppError>,
        storage: Option<CredentialStorageOutcome>,
        can_prompt: bool,
        cx: &mut App,
    ) -> Option<SyncDialog> {
        use locale::sync;

        status::end_sync(cx);
        let kind = request.kind();
        let operation = request.operation();
        let remote_menu = request.is_remote_menu_fetch();
        let refresh = matches!(
            request,
            SyncRequest::Fetch {
                source: FetchSource::Refresh,
                ..
            }
        );
        let scoped = refresh
            || remote_menu
            || matches!(
                request,
                SyncRequest::BranchPush(_) | SyncRequest::DeleteRemote { .. }
            );
        let show_notice = !scoped || self.is_active();
        match result {
            Ok(skipped_tags) if !skipped_tags.is_empty() => {
                status::record_partial(&self.target, &self.label, operation, cx);
                if show_notice {
                    status::sync_info(request.success(&skipped_tags), cx);
                }
                None
            }
            Ok(skipped_tags) => {
                status::record(&self.target, &self.label, operation, true, cx);
                if show_notice {
                    match storage {
                        Some(CredentialStorageOutcome::Fallback) => {
                            status::sync_info(sync("credentialFallback"), cx)
                        }
                        Some(CredentialStorageOutcome::Failed) => {
                            status::notice(sync("credentialSaveFailed"), false, cx)
                        }
                        _ => status::notice(request.success(&skipped_tags), true, cx),
                    }
                }
                None
            }
            Err(error) if error.code() == SYNC_CANCELLED => {
                status::record_cancelled(&self.target, &self.label, operation, cx);
                if show_notice {
                    status::sync_info(sync("cancelled"), cx);
                }
                None
            }
            Err(error) => {
                if can_prompt && let Some((remote, origin)) = crate::fetch_auth::challenge(&error) {
                    if self.poll.is_none() {
                        self.record_sync_auth_cancelled(operation, cx);
                        return None;
                    }
                    status::await_sync_credentials(cx);
                    return Some(SyncDialog::Credentials { remote, origin });
                }
                status::record(&self.target, &self.label, operation, false, cx);
                if !show_notice {
                    return None;
                }
                if refresh || remote_menu || request.delete_dialog().is_some() {
                    status::notice(locale::app_error(&error), false, cx);
                    return None;
                }
                status::notice(kind.failure(), false, cx);
                self.poll
                    .is_some()
                    .then(|| SyncDialog::Error(locale::app_error(&error)))
            }
        }
    }

    fn present_sync_dialog(
        &self,
        request: &SyncRequest,
        dialog: &SyncDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let operation = request.operation();
        let host = request.delete_dialog();
        let remote_menu = request.is_remote_menu_fetch();
        if self.poll.is_none()
            || host.is_some_and(|host| !host.upgrade().is_some_and(|form| form.read(cx).is_open()))
        {
            if matches!(dialog, SyncDialog::Credentials { .. }) {
                status::end_sync(cx);
                self.record_sync_auth_cancelled(operation, cx);
            }
            return false;
        }
        if host.is_none() && window.has_active_dialog(cx) {
            return true;
        }
        match dialog {
            SyncDialog::Error(message) => crate::ui::show_error(message.clone(), window, cx),
            SyncDialog::Credentials { remote, origin } => {
                let owner = cx.weak_entity();
                let retry = request.with_remote(remote.clone());
                let retry_origin = origin.clone();
                let auth_host = host.cloned();
                let prompt =
                    crate::fetch_auth::open(remote, window, cx, move |auth, window, cx| {
                        if let Some(host) = &auth_host {
                            _ = host.update(cx, |form, _| form.set_authentication(None));
                        }
                        status::end_sync(cx);
                        _ = owner.update(cx, |view, cx| {
                            let started = auth.is_some_and(|auth| {
                                view.start_sync(
                                    retry.clone(),
                                    Some(auth.for_remote_origin(retry_origin.clone())),
                                    window,
                                    cx,
                                )
                            });
                            if !started {
                                view.record_sync_auth_cancelled(operation, cx);
                                if remote_menu && view.is_active() {
                                    status::sync_info(locale::sync("cancelled"), cx);
                                }
                            }
                        });
                    });
                if let Some(host) = host {
                    _ = host.update(cx, |form, _| form.set_authentication(Some(prompt)));
                }
            }
        }
        false
    }

    fn record_sync_auth_cancelled(&self, operation: &'static str, cx: &mut App) {
        status::record_cancelled(&self.target, &self.label, operation, cx);
    }

    pub(crate) fn workspace_refreshed(&mut self, cx: &mut Context<Self>) {
        if self.is_active() {
            self.stashes.update(cx, |panel, cx| panel.refresh(cx));
            self.refresh_after_sync(SyncKind::Fetch, cx);
        } else {
            self.refresh_after_activation = true;
        }
    }

    fn refresh_after_sync(&mut self, kind: SyncKind, cx: &mut Context<Self>) {
        self.history.update(cx, |history, cx| history.reload(cx));
        self.branches.update(cx, |panel, cx| panel.refresh(cx));
        if let Some(panel) = &self.health {
            panel.update(cx, |panel, cx| panel.invalidate(cx));
        }
        if kind == SyncKind::Pull {
            self.stashes.update(cx, |panel, cx| panel.refresh(cx));
            self.refresh_after_write(cx);
        } else {
            self.status_request += 1;
            self.refreshing = false;
            self.refresh(cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing || self.index_write == IndexWrite::Writing {
            return;
        }
        self.refreshing = true;
        self.status_request += 1;
        let request = self.status_request;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            let status = working_copy::status(&repo, &target.repo);
            let pause = (status.is_ok() && interactive_rebase_paused(&repo)).then(|| {
                prepare_paused_rebase(&target.core, &target.workspace, &target.repo).map(Arc::new)
            });
            let details = list_remote_details(&repo);
            let remotes = details.as_ref().map_or_else(
                |_| list_remotes(&repo).unwrap_or_default(),
                |entries| entries.iter().map(|entry| entry.name.clone()).collect(),
            );
            Ok::<_, AppError>((status, pause, remotes, details))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                if v.status_request != request {
                    return;
                }
                v.refreshing = false;
                let refresh_after_write = v.index_write == IndexWrite::Refreshing;
                v.index_write = IndexWrite::Idle;
                let result = result.and_then(|(status, rebase_pause, remotes, details)| {
                    v.remotes
                        .update(cx, |panel, cx| panel.update_entries(details, cx));
                    v.branches
                        .update(cx, |panel, cx| panel.update_remotes(remotes, cx));
                    status.map(|status| (status, rebase_pause))
                });
                match result {
                    Ok((status, rebase_pause)) => {
                        v.rebase_pause = rebase_pause;
                        let selected = v.selected.as_ref().and_then(|s| {
                            reconcile(
                                s,
                                v.status.as_ref().map_or(&[], |wc| wc.files.as_slice()),
                                &status.files,
                            )
                        });
                        if v.status.as_ref() != Some(&status) {
                            v.history.update(cx, |h, cx| h.update_head(&status, cx));
                            if v.status.as_ref().is_some_and(|previous| {
                                previous.sha != status.sha
                                    || previous.branch != status.branch
                                    || previous.upstream != status.upstream
                                    || previous.ahead != status.ahead
                                    || previous.behind != status.behind
                            }) {
                                v.branches.update(cx, |panel, cx| panel.refresh(cx));
                            }
                            v.file_count = status
                                .files
                                .iter()
                                .map(|f| &f.path)
                                .collect::<HashSet<_>>()
                                .len();
                            for staged in [false, true] {
                                v.groups[staged as usize].refresh(
                                    status
                                        .files
                                        .iter()
                                        .filter(|f| f.staged == staged)
                                        .map(|f| f.path.as_str()),
                                    cx,
                                );
                            }
                        }
                        v.status = Some(status);
                        v.status_error = None;
                        if v.selected != selected
                            || (refresh_after_write && v.mode == Mode::Changes)
                            || (v.poll.is_some() && v.mode == Mode::Changes && !v.loading_patch)
                        {
                            v.select(selected, cx);
                        }
                    }
                    Err(e) => {
                        v.status_error = Some(e.to_string());
                        v.patch_request += 1;
                        v.patch_task = None;
                        v.loading_patch = false;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_index(
        &mut self,
        staged: bool,
        paths: Vec<String>,
        bulk: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode != Mode::Changes || paths.is_empty() || window.has_active_dialog(cx) {
            return;
        }
        if bulk {
            self.groups[staged as usize].marked.clear();
        }
        if self.index_write == IndexWrite::Writing {
            self.pending_index_edits.push_back((staged, paths));
            cx.notify();
        } else {
            self.start_index_edit(staged, paths, cx);
        }
    }

    fn begin_write(&mut self) {
        self.index_write = IndexWrite::Writing;
        // Discard any status read that started before the index changes.
        self.status_request += 1;
        self.refreshing = false;
        // Prevent a preview read in flight from publishing the old index snapshot.
        self.patch_request += 1;
        self.patch_task = None;
        self.loading_patch = false;
    }

    fn finish_write(
        &mut self,
        operation: &'static str,
        error: Option<gitwave_core::domain::error::AppError>,
        cx: &mut Context<Self>,
    ) {
        crate::status::record(&self.target, &self.label, operation, error.is_none(), cx);
        if error.is_none()
            && let Some(panel) = &self.health
        {
            panel.update(cx, |p, cx| p.invalidate(cx));
        }
        self.write_error = error.as_ref().map(locale::app_error);
        self.refresh_after_write(cx);
    }

    fn refresh_after_write(&mut self, cx: &mut Context<Self>) {
        if let Some((staged, paths)) = self.pending_index_edits.pop_front() {
            self.start_index_edit(staged, paths, cx);
        } else {
            self.index_write = IndexWrite::Refreshing;
            self.refresh(cx);
            cx.notify();
        }
    }

    pub(crate) fn conflicts(&self) -> &Entity<conflicts::Panel> {
        &self.conflicts
    }

    pub(crate) fn begin_branch_metadata(&mut self, cx: &mut Context<Self>) -> bool {
        self.can_save_stash(cx) && self.begin_conflict_write(cx)
    }

    pub(crate) fn is_active(&self) -> bool {
        self.poll.is_some()
    }

    pub(crate) fn active_target(&self) -> Option<Repository> {
        self.is_active().then(|| self.target.clone())
    }

    pub(crate) fn finish_branch_metadata(&mut self, succeeded: bool, cx: &mut Context<Self>) {
        self.finish_conflict_write(succeeded, cx);
    }

    pub(crate) fn record_branch_deletion(
        &self,
        result: &gitwave_core::domain::error::Result<crate::branch_metadata::WriteOutcome>,
        cx: &mut Context<Self>,
    ) {
        let title = locale::branches("deleteDialog.title");
        if result.as_ref().is_ok_and(|outcome| outcome.is_partial()) {
            status::record_partial(&self.target, &self.label, title, cx);
        } else {
            status::record(&self.target, &self.label, title, result.is_ok(), cx);
        }
    }

    pub(crate) fn begin_conflict_write(&mut self, cx: &mut Context<Self>) -> bool {
        if self.poll.is_none() || !self.can_start_index_write() {
            return false;
        }
        self.begin_write();
        cx.notify();
        true
    }

    pub(crate) fn finish_conflict_write(&mut self, succeeded: bool, cx: &mut Context<Self>) {
        if succeeded {
            self.history.update(cx, |history, cx| history.reload(cx));
            if let Some(panel) = &self.health {
                panel.update(cx, |panel, cx| panel.invalidate(cx));
            }
        }
        self.refresh_after_write(cx);
    }

    pub(crate) fn is_partial_target(&self, path: &str, staged: bool) -> bool {
        self.mode == Mode::Changes
            && self.poll.is_some()
            && self
                .selected
                .as_ref()
                .is_some_and(|file| file.path == path && file.staged == staged)
            && self.status.as_ref().is_some_and(|status| {
                status.files.iter().any(|file| {
                    file.path == path
                        && file.staged == staged
                        && file.kind == FileStatusKind::Modified
                })
            })
    }

    pub(crate) fn can_start_index_write(&self) -> bool {
        self.index_write == IndexWrite::Idle
    }

    pub(crate) fn has_pending_index_write(&self) -> bool {
        self.index_write == IndexWrite::Writing || !self.pending_index_edits.is_empty()
    }

    pub(crate) fn partial_refresh_complete(&self) -> bool {
        self.can_start_index_write() && !self.loading_patch
    }

    pub(crate) fn begin_partial_write(
        &mut self,
        path: &str,
        staged: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_partial_target(path, staged) || !self.can_start_index_write() {
            return false;
        }
        self.begin_write();
        cx.notify();
        true
    }

    pub(crate) fn finish_partial_write(&mut self, cx: &mut Context<Self>) {
        self.refresh_after_write(cx);
    }

    fn start_index_edit(&mut self, staged: bool, paths: Vec<String>, cx: &mut Context<Self>) {
        self.begin_write();
        let repo = self.target.clone();
        let write = if staged { unstage_files } else { stage_files };
        let task = cx
            .background_executor()
            .spawn(async move { write(&repo.core, &repo.workspace, Some(&repo.repo), paths) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                let operation = text("action", if staged { "unstage" } else { "stage" });
                v.finish_write(operation, result.err(), cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn request_discard(&mut self, selected: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.context_available(window, cx) {
            return;
        }
        let Some(status) = self.status.as_ref() else {
            return;
        };
        let marked = &mut self.groups[0].marked;
        let files = status
            .files
            .iter()
            .filter(|file| {
                !file.staged
                    && file.kind != FileStatusKind::Renamed
                    && (!selected || marked.contains(&file.path))
            })
            .cloned()
            .collect::<Vec<_>>();
        if selected {
            marked.clear();
            cx.notify();
        }
        if files.is_empty() {
            return;
        }
        self.discard_menu.trigger.focus(window, cx);
        self.confirm_discard(&files, window, cx);
    }

    fn confirm_discard(&self, files: &[FileChange], window: &mut Window, cx: &mut Context<Self>) {
        let paths: Vec<_> = files.iter().map(|file| file.path.clone()).collect();
        let owner = cx.weak_entity();
        discard::confirm(files, window, cx, move |_, cx| {
            _ = owner.update(cx, |view, cx| view.discard_paths(paths.clone(), cx));
        });
    }

    fn dismiss_file_context(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<FileChange> {
        let menu = self.file_context.take()?;
        menu.source.focus(window, cx);
        cx.notify();
        Some(menu.file)
    }

    pub fn clear_file_context(&mut self, cx: &mut Context<Self>) {
        if self.file_context.take().is_some() {
            cx.notify();
        }
    }

    fn open_file_context(
        &mut self,
        file: &FileChange,
        source: &FocusHandle,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.context_available(window, cx) {
            return false;
        }
        self.branches.update(cx, |panel, cx| panel.clear_menu(cx));
        self.file_context = Some(file_context::Menu::open(
            file.clone(),
            source.clone(),
            origin,
            window,
            cx,
        ));
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
        true
    }

    fn apply_file_context(
        &mut self,
        action: file_context::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.dismiss_file_context(window, cx) else {
            return;
        };
        if !self.context_available(window, cx) || !self.is_context_file(&file) {
            return;
        }
        match action {
            file_context::Action::Discard if file.kind != FileStatusKind::Renamed => {
                self.confirm_discard(std::slice::from_ref(&file), window, cx);
            }
            file_context::Action::Ignore
                if file.kind == FileStatusKind::Untracked && file.path != ".gitignore" =>
            {
                let owner = cx.weak_entity();
                crate::ignore::confirm(&file.path, window, cx, move |pattern, _, cx| {
                    _ = owner.update(cx, |view, cx| {
                        view.edit_worktree(
                            text("ignore", "title"),
                            move |repo| {
                                ignore_path(&repo.core, &repo.workspace, Some(&repo.repo), pattern)
                            },
                            cx,
                        );
                    });
                });
            }
            _ => {}
        }
    }

    fn context_available(&self, window: &mut Window, cx: &mut App) -> bool {
        self.is_editing_changes(cx)
            && self.can_start_index_write()
            && self.write_error.is_none()
            && !window.has_active_dialog(cx)
    }

    pub(crate) fn is_editing_changes(&self, cx: &App) -> bool {
        self.mode == Mode::Changes && !self.layout.read(cx).focused && self.poll.is_some()
    }

    fn is_context_file(&self, file: &FileChange) -> bool {
        self.status.as_ref().is_some_and(|status| {
            status.files.iter().any(|current| {
                !current.staged && current.path == file.path && current.kind == file.kind
            })
        })
    }

    fn discard_paths(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.edit_worktree(
            text("action", "discard"),
            move |repo| discard_changes(&repo.core, &repo.workspace, Some(&repo.repo), paths),
            cx,
        );
    }

    pub(crate) fn begin_gitignore_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_editing_changes(cx) || !self.can_start_index_write() {
            return false;
        }
        self.begin_write();
        cx.notify();
        true
    }

    pub(crate) fn finish_gitignore_edit(&mut self, saved: bool, cx: &mut Context<Self>) {
        if saved && let Some(panel) = &self.health {
            panel.update(cx, |panel, cx| panel.invalidate(cx));
        }
        self.refresh_after_write(cx);
    }

    fn edit_worktree(
        &mut self,
        operation: &'static str,
        run: impl FnOnce(Repository) -> Result<(), gitwave_core::domain::error::AppError>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.mode != Mode::Changes || self.poll.is_none() || !self.can_start_index_write() {
            return;
        }
        self.begin_write();
        let repo = self.target.clone();
        let task = cx.background_executor().spawn(async move { run(repo) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            _ = view.update(cx, |view, cx| {
                view.finish_write(operation, result.err(), cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn amend_for_current_head(&self) -> Option<&AmendTarget> {
        let status = self.status.as_ref()?;
        self.amend_target
            .as_ref()
            .filter(|target| target.matches(status))
    }

    fn prepare_amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(status) = &self.status else {
            return;
        };
        let Some(message) = &status.head_message else {
            return;
        };
        if self.mode != Mode::Changes
            || self.index_write == IndexWrite::Writing
            || self.generating_message
        {
            return;
        }
        if self.amend_for_current_head().is_some() {
            if let Some(draft) = &self.draft {
                draft.input.update(cx, |input, cx| {
                    input.set_value(message.clone(), window, cx);
                    input.focus(window, cx);
                });
            }
            return;
        }
        let target = AmendTarget {
            branch: status.branch.clone(),
            head: status.sha.clone(),
        };
        let owner = cx.weak_entity();
        composer::confirm_amend(status.upstream.is_some(), window, cx, move |window, cx| {
            _ = owner.update(cx, |view, cx| {
                if view.mode == Mode::Changes
                    && view.index_write != IndexWrite::Writing
                    && let Some(status) =
                        view.status.as_ref().filter(|status| target.matches(status))
                    && let Some(message) = status.head_message.clone()
                    && let Some(draft) = &view.draft
                {
                    view.amend_target = Some(target.clone());
                    draft
                        .input
                        .update(cx, |input, cx| input.set_value(message, window, cx));
                    cx.notify();
                }
            });
        });
    }

    fn can_commit(&self, cx: &App) -> bool {
        self.mode == Mode::Changes
            && self.index_write == IndexWrite::Idle
            && !self.generating_message
            && self.status_error.is_none()
            && (self.amend_for_current_head().is_some()
                || self
                    .status
                    .as_ref()
                    .is_some_and(|status| status.files.iter().any(|file| file.staged)))
            && self
                .draft
                .as_ref()
                .is_some_and(|draft| composer::has_message(&draft.input.read(cx).value()))
    }

    fn restore_message(&mut self, previous: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.generating_message {
            return;
        }
        if let Some(draft) = &self.draft {
            draft
                .input
                .update(cx, |input, cx| input.set_value(previous, window, cx));
        }
        self.previous_message = None;
        cx.notify();
    }

    fn request_commit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.generating_message
            || self.index_write == IndexWrite::Writing
            || window.has_active_dialog(cx)
        {
            return;
        }
        let workspace = match gitwave_core::application::use_cases::get_workspace(
            &self.target.core,
            self.target.workspace.clone(),
        ) {
            Ok(workspace) => workspace,
            Err(error) => {
                self.write_error = Some(locale::app_error(&error));
                cx.notify();
                return;
            }
        };
        if workspace
            .settings
            .ai_provider
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty()
        {
            composer::prompt_provider(window, cx);
            return;
        }
        let runtime = match crate::native_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.write_error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.generating_message = true;
        self.message_request += 1;
        let request = self.message_request;
        let target = self.target.clone();
        let language = Some(crate::preferences::ai_language().to_owned());
        let response = runtime.spawn(async move {
            gitwave_core::application::use_cases::generate_commit_message(
                &target.core,
                target.workspace,
                Some(target.repo),
                language,
            )
            .await
            .map_err(|error| locale::app_error(&error))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            _ = cx.update(|window, cx| {
                _ = this.update(cx, |view, cx| {
                    if view.message_request != request || view.index_write != IndexWrite::Idle {
                        if view.message_request == request {
                            view.generating_message = false;
                        }
                        return;
                    }
                    view.generating_message = false;
                    match result {
                        Ok(Ok(outcome)) => {
                            if outcome.used_fallback {
                                status::inform(
                                    text("ai", "fallbackNotice")
                                        .replace("{{provider}}", &outcome.provider_used),
                                    cx,
                                );
                            }
                            if let Some(draft) = &view.draft {
                                let current = draft.input.read(cx).value().to_string();
                                view.previous_message = Some(current);
                                let suggestion = outcome.text;
                                draft.input.update(cx, |input, cx| {
                                    input.set_value(suggestion, window, cx);
                                });
                            }
                        }
                        Ok(Err(error)) => view.write_error = Some(error),
                        Err(error) => view.write_error = Some(error.to_string()),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn commit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_commit(cx) || window.has_active_dialog(cx) {
            return;
        }
        let draft = self
            .draft
            .as_ref()
            .expect("ready commit draft")
            .input
            .clone();
        let submitted = draft.read(cx).value();
        let message = submitted.to_string();
        let repo = self.target.clone();
        let amend = self.amend_for_current_head().cloned();
        self.message_request += 1;
        self.generating_message = false;
        self.begin_write();
        let task = cx.background_executor().spawn(async move {
            if let Some(target) = amend {
                let path = selected_repo_path(&repo.core, &repo.workspace, &repo.repo)?;
                working_copy::amend_commit_at(
                    &repo.core.open_repo(&path)?,
                    &message,
                    &target.branch,
                    &target.head,
                )
            } else {
                commit(&repo.core, &repo.workspace, Some(&repo.repo), message)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = cx.update(|window, cx| {
                _ = this.update(cx, |view, cx| {
                    let error = match result {
                        Ok(oid) => {
                            if draft.read(cx).value() == submitted {
                                draft.update(cx, |input, cx| input.set_value("", window, cx));
                                view.amend_target = None;
                                view.previous_message = None;
                            }
                            view.last_commit = Some(oid);
                            view.history.update(cx, |history, cx| history.reload(cx));
                            None
                        }
                        Err(error) => Some(error),
                    };
                    view.finish_write(text("messageBox", "commit"), error, cx);
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn open_blame(&mut self, path: String, cx: &mut Context<Self>) {
        self.blame = Some(crate::blame::Session {
            path: path.clone(),
            lines: None,
            scroll: UniformListScrollHandle::new(),
        });
        let target = self.target.clone();
        let expected = path.clone();
        let task = cx
            .background_executor()
            .spawn(async move { crate::blame::load(&target, &path) });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            _ = this.update(cx, |view, cx| {
                let Some(session) = &mut view.blame else {
                    return;
                };
                if session.path != expected {
                    return;
                }
                session.lines = Some(loaded);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select(&mut self, selected: Option<Selection>, cx: &mut Context<Self>) {
        self.patch_request += 1;
        self.patch_task = None;
        let id = self.patch_request;
        if self.selected != selected {
            self.patch = None;
            self.blame = None;
        }
        self.selected = selected.clone();
        self.loading_patch = false;
        self.patch_error = None;
        cx.notify();
        let Some(file) = selected.filter(|_| {
            self.is_active() && self.mode == Mode::Changes && self.index_write == IndexWrite::Idle
        }) else {
            return;
        };
        self.loading_patch = true;
        let target = self.target.clone();
        let previous = self
            .patch
            .as_ref()
            .and_then(|patch| patch.image_snapshot(cx));
        let task = cx.background_executor().spawn(async move {
            let req = DiffPreviewRequest {
                path: Some(file.path),
                staged: Some(file.staged),
                commit_oid: None,
                compare: None,
                stash_oid: None,
                expanded: false,
            };
            LoadedPatch::load(&target, &req, previous).await
        });
        self.patch_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                if v.patch_request != id {
                    return;
                }
                v.loading_patch = false;
                match result {
                    Ok(patch) => v.patch = Some(patch.mount(v.patch.as_deref(), cx)),
                    Err(e) => v.patch_error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn release_image_patch(&mut self) {
        if self
            .selected
            .as_ref()
            .is_some_and(|file| crate::image_diff::is_image_path(&file.path))
        {
            self.patch_request += 1;
            self.patch_task = None;
            self.patch = None;
            self.patch_error = None;
            self.loading_patch = false;
        }
    }

    fn navigate(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode == Mode::History && mode != Mode::History {
            self.clear_history_menu(cx);
            self.branches
                .update(cx, |panel, cx| panel.cancel_history_preparation(cx));
        }
        if self.mode == Mode::Changes && mode != Mode::Changes {
            self.release_image_patch();
        }
        self.mode = mode;
        self.history
            .update(cx, |v, cx| v.show_image_previews(mode == Mode::History, cx));
        self.layout.update(cx, |l, cx| {
            l.focused = false;
            cx.notify();
        });
        if mode == Mode::Changes {
            self.refresh(cx);
        }
        cx.notify();
    }

    pub(crate) fn locate(&mut self, oid: String, cx: &mut Context<Self>) {
        self.navigate(Mode::History, cx);
        self.history
            .update(cx, |history, cx| history.locate(oid, cx));
    }

    fn nav_action(
        &self,
        mode: Mode,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = self.status.as_ref().map(|_| self.file_count);
        let selected = self.mode == mode;
        let button = div()
            .id(mode.id())
            .role(Role::Button)
            .aria_label(mode.label())
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .min_h(px(32.))
            .px_2()
            .text_size(px(14.))
            // Web paints the whole item primary only while it is selected.
            // The shared icon keeps its own secondary paint, so the mark below
            // sets this same color itself.
            .text_color(rgb(if selected {
                crate::palette::text_primary()
            } else {
                crate::palette::text_secondary()
            }))
            .hover(|d| d.bg(rgb(crate::palette::row_hover())))
            .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())));
        button
            .when(!compact, |d| {
                d.border_l(px(3.))
                    .border_color(if selected {
                        rgb(crate::palette::accent()).into()
                    } else {
                        transparent_black()
                    })
                    .child({
                        let name = if mode == Mode::History {
                            "rotate-ccw-clock"
                        } else {
                            "file-diff"
                        };
                        svg()
                            .path(format!("icons/{name}.svg"))
                            .size(px(16.))
                            .text_color(rgb(if selected {
                                crate::palette::text_primary()
                            } else {
                                crate::palette::text_secondary()
                            }))
                    })
            })
            .when(selected, |d| {
                d.bg(rgb(crate::palette::selection()))
                    .font_weight(FontWeight::MEDIUM)
            })
            .child(div().flex_1().child(mode.label()))
            .when(!compact && mode == Mode::Changes, |d| {
                d.when_some(count, |d, c| d.child(c.to_string()))
            })
            .on_click(cx.listener(move |v, _, _, cx| v.navigate(mode, cx)))
    }

    fn diff(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = &self.patch_error {
            return div()
                .p_3()
                .child(error.clone())
                .child(
                    div()
                        .id("retry-diff")
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                        .child("Retry")
                        .on_click(cx.listener(|v, _, _, cx| v.select(v.selected.clone(), cx))),
                )
                .into_any_element();
        }
        match (&self.selected, &self.patch) {
            (Some(file), Some(patch)) => {
                let scroll = window
                    .use_keyed_state(
                        SharedString::from(format!(
                            "changes-diff-scroll/{}/{}",
                            file.path, file.staged
                        )),
                        cx,
                        |_, _| UniformListScrollHandle::new(),
                    )
                    .read(cx)
                    .clone();
                if let Some(session) = &self.blame
                    && session.path == file.path
                {
                    return crate::blame::view(
                        session,
                        cx.listener(|view, _, _, cx| {
                            view.blame = None;
                            cx.notify();
                        }),
                        cx,
                    );
                }
                let blame_path = file.path.clone();
                diff::viewer(
                    cx,
                    patch,
                    file.path.clone(),
                    Some(file.staged),
                    self.side_by_side,
                    cx.listener(|v, _, _, cx| {
                        v.side_by_side = !v.side_by_side;
                        cx.notify();
                    }),
                    Some(Box::new(cx.listener(move |view, _, _, cx| {
                        view.open_blame(blame_path.clone(), cx);
                    }))),
                    Some(&scroll),
                )
            }
            (Some(_), None) => div().p_3().child("Loading…").into_any_element(),
            _ => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(14.))
                        .child("No file selected"),
                )
                .child("Click a file on the left to see its diff.")
                .into_any_element(),
        }
    }

    fn changes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(e) = &self.status_error {
            return div()
                .p_3()
                .child(e.clone())
                .child(
                    div()
                        .id("retry-status")
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                        .child("Retry")
                        .on_click(cx.listener(|v, _, _, cx| v.refresh(cx))),
                )
                .into_any_element();
        }
        let Some(wc) = &self.status else {
            return div().p_3().child("Loading…").into_any_element();
        };
        let mut diff = self.diff(window, cx);
        if let Some(selected) = &self.selected
            && self.is_partial_target(&selected.path, selected.staged)
        {
            let selected = selected.clone();
            diff = div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    crate::ui::button(
                        cx,
                        crate::partial_stage::title(selected.staged),
                        self.can_start_index_write() && self.write_error.is_none(),
                        cx.listener(move |view, _, window, cx| {
                            if !view.can_start_index_write()
                                || view.write_error.is_some()
                                || !view.is_partial_target(&selected.path, selected.staged)
                                || window.has_active_dialog(cx)
                            {
                                return;
                            }
                            crate::partial_stage::open(
                                view.target.clone(),
                                selected.path.clone(),
                                selected.staged,
                                cx.weak_entity(),
                                window,
                                cx,
                            );
                        }),
                    )
                    .self_start()
                    .flex_none()
                    .border_color(transparent_black()),
                )
                .child(div().flex_1().min_h_0().child(diff))
                .into_any_element();
        }
        if self.layout.read(cx).focused {
            return diff;
        }
        let mut files = div().size_full().flex().flex_col();
        for staged in [false, true] {
            let group: Vec<_> = wc.files.iter().filter(|f| f.staged == staged).collect();
            let name = text("section", if staged { "staged" } else { "unstaged" });
            let action = text("action", if staged { "unstage" } else { "stage" });
            let state = &self.groups[staged as usize];
            let mut list = div()
                .id(name)
                .role(Role::ListBox)
                .aria_label(name)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&state.scroll);
            if group.is_empty() {
                list = list.child(div().px_2().py_1().child(text(
                    "section",
                    if staged { "noStaged" } else { "noUnstaged" },
                )));
            }
            for file in &group {
                let selected = Selection::from(*file);
                let keyboard = selected.clone();
                let row_focus = state.handle(&file.path).clone();
                let context_file = (!staged).then(|| (*file).clone());
                let pointer_context = context_file.clone();
                let context_focus = row_focus.clone();
                let context_origin = (!staged).then(|| Rc::new(Cell::new(Point::default())));
                let keyboard_origin = context_origin.clone();
                let tab_stop = state.tab_stop(&file.path);
                let stage_path = file.path.clone();
                let stage_label = text(
                    "fileSection",
                    if staged { "unstageFile" } else { "stageFile" },
                )
                .replace("{{path}}", &file.path);
                let (letter, tint) = match file.kind {
                    // Web `text-status-active`. Light success stays #17c964.
                    FileStatusKind::Added => ("A", 0x17c964),
                    FileStatusKind::Modified => ("M", 0xa96b12),
                    FileStatusKind::Deleted => ("D", 0xc53e51),
                    FileStatusKind::Renamed => ("R", 0x158c93),
                    FileStatusKind::Copied => ("C", 0x158c93),
                    // Web `text-text-muted`. Light Tide uses #7a8692.
                    FileStatusKind::Untracked => ("?", crate::palette::text_muted()),
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("{name}/{}", file.path)))
                        .role(Role::ListBoxOption)
                        .aria_selected(state.marked.contains(&file.path))
                        .aria_label(file.path.clone())
                        .track_focus(&row_focus.clone().tab_stop(tab_stop))
                        .when_some(context_origin, |row, origin| {
                            row.on_prepaint(move |bounds, _, _| {
                                origin.set(point(bounds.left() + px(12.), bounds.bottom()));
                            })
                        })
                        .when_some(pointer_context, |row, file| {
                            row.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |view, e: &MouseDownEvent, w, cx| {
                                    view.open_file_context(
                                        &file,
                                        &context_focus,
                                        e.position,
                                        w,
                                        cx,
                                    );
                                }),
                            )
                        })
                        .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .text_size(px(12.))
                        .border_l(px(3.))
                        .border_color(transparent_black())
                        .when(
                            self.selected.as_ref() == Some(&selected)
                                || state.marked.contains(&file.path),
                            |d| d.border_color(rgb(crate::palette::accent())),
                        )
                        .when(state.marked.contains(&file.path), |d| {
                            d.bg(rgb(crate::palette::history_selection()))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .child(
                            div()
                                .id("stage-file-tooltip")
                                .flex_none()
                                .tooltip(move |w, cx| Tooltip::new(action).build(w, cx))
                                .child(
                                    Button::new("stage-file")
                                        .tab_stop(tab_stop)
                                        .accessibility_label(stage_label)
                                        .size(px(20.))
                                        .rounded(px(4.))
                                        .font(crate::fonts::mono())
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(tint))
                                        .when(!staged, |d| d.opacity(0.8))
                                        .hover(|d| d.bg(rgb(crate::palette::secondary())))
                                        .focus_visible(|d| {
                                            d.border_1().border_color(rgb(crate::palette::accent()))
                                        })
                                        .child(letter)
                                        .on_click(cx.listener(move |v, _, window, cx| {
                                            cx.stop_propagation();
                                            v.edit_index(
                                                staged,
                                                vec![stage_path.clone()],
                                                false,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(file.path.clone()))
                        .when(file.additions > 0 || file.deletions > 0, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .gap(px(6.))
                                    .font(crate::fonts::mono())
                                    .when(file.additions > 0, |stats| {
                                        stats.child(
                                            div()
                                                .text_color(rgb(0x22834c))
                                                .child(format!("+{}", file.additions)),
                                        )
                                    })
                                    .when(file.deletions > 0, |stats| {
                                        stats.child(
                                            div()
                                                .text_color(rgb(0xc53e51))
                                                .child(format!("-{}", file.deletions)),
                                        )
                                    }),
                            )
                        })
                        .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                            // The key-down handler applies Space, ranges and modifiers.
                            // GPUI also emits an unmodified click on key-up.
                            if matches!(e, ClickEvent::Keyboard(_)) {
                                return;
                            }
                            v.groups[staged as usize].mark(&selected.path, e.modifiers(), false);
                            v.select(Some(selected.clone()), cx);
                        }))
                        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                            if !row_focus.is_focused(w) {
                                return;
                            }
                            let mods = e.keystroke.modifiers;
                            let key = e.keystroke.key.as_str();
                            if ((key == "f10" && mods.shift)
                                || matches!(key, "menu" | "context-menu"))
                                && let (Some(file), Some(origin)) =
                                    (&context_file, &keyboard_origin)
                                && v.open_file_context(file, &row_focus, origin.get(), w, cx)
                            {
                                return;
                            }
                            let group = &mut v.groups[staged as usize];
                            if let Some((path, handle)) = group.step(&keyboard.path, key) {
                                handle.focus(w, cx);
                                if !(mods.control || mods.platform) {
                                    group.mark(&path, mods, false);
                                    v.select(Some(Selection { path, staged }), cx);
                                }
                            } else if matches!(key, "enter" | "space") {
                                group.mark(&keyboard.path, mods, key == "space");
                                v.select(Some(keyboard.clone()), cx);
                            } else {
                                return;
                            }
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        })),
                );
            }
            let mut header = div()
                .id(SharedString::from(format!("{name}-actions")))
                .px_2()
                .h(px(36.))
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .text_size(px(12.))
                .overflow_x_scroll()
                .child(
                    div()
                        .mr_auto()
                        .px_1()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        // Web `text-text-secondary`. Light Tide is #4a5560.
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(
                            text("fileSection", "titleWithCount")
                                .replace("{{title}}", name)
                                .replace("{{total}}", &group.len().to_string()),
                        ),
                );
            let all: Vec<_> = group.iter().map(|file| file.path.clone()).collect();
            let all_action = text("action", if staged { "unstageAll" } else { "stageAll" });
            header = header.child(index_button(
                cx,
                all_action,
                text("fileSection", "allFilesTooltip"),
                true,
                !all.is_empty(),
                cx.listener(move |v, _, window, cx| {
                    v.edit_index(staged, all.clone(), false, window, cx)
                }),
            ));
            let marked: Vec<_> = group
                .iter()
                .filter(|file| state.marked.contains(&file.path))
                .map(|file| file.path.clone())
                .collect();
            if !marked.is_empty() {
                header = header.child(index_button(
                    cx,
                    action,
                    text("fileSection", "selectedFilesTooltip"),
                    false,
                    true,
                    cx.listener(move |v, _, window, cx| {
                        v.edit_index(staged, marked.clone(), true, window, cx)
                    }),
                ));
            }
            if !staged && !group.is_empty() {
                let owner = cx.weak_entity();
                header = header.child(discard::more(
                    &self.discard_menu,
                    self.can_start_index_write() && self.write_error.is_none(),
                    !state.marked.is_empty(),
                    move |selected, window, cx| {
                        let owner = owner.clone();
                        window.defer(cx, move |window, cx| {
                            _ = owner
                                .update(cx, |view, cx| view.request_discard(selected, window, cx));
                        });
                    },
                ));
            }
            files = files.child(
                div()
                    .id(name)
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(!staged, |section| {
                        section
                            .border_b_1()
                            .border_color(rgb(crate::palette::border()))
                    })
                    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                        let mods = e.keystroke.modifiers;
                        if e.keystroke.key.eq_ignore_ascii_case("a")
                            && !mods.shift
                            && (mods.control || mods.platform)
                        {
                            v.groups[staged as usize].mark_all();
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .child(header)
                    .child(list),
            );
        }
        let files = files.child(
            div().flex().flex_none().justify_end().px_2().child(
                crate::ui::button(
                    cx,
                    locale::gitignore("title"),
                    self.can_start_index_write() && self.write_error.is_none(),
                    cx.listener(|view, _, window, cx| {
                        if view.context_available(window, cx) {
                            view.gitignore_focus.focus(window, cx);
                            crate::gitignore_editor::open(
                                view.target.clone(),
                                cx.weak_entity(),
                                window,
                                cx,
                            );
                        }
                    }),
                )
                .track_focus(&self.gitignore_focus)
                .border_color(transparent_black()),
            ),
        );
        let editor = self.commit_editor(window, cx);
        let files_and_editor = split::panes(
            Divider::ChangesEditor,
            &self.layout,
            files,
            editor,
            window,
            cx,
        );
        split::panes(
            Divider::ChangesFiles,
            &self.layout,
            files_and_editor,
            diff,
            window,
            cx,
        )
        .into_any_element()
    }

    fn commit_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let draft = self
            .draft
            .get_or_insert_with(|| {
                let draft = composer::Draft::new(window, cx);
                cx.observe(&draft.input, |_, _, cx| cx.notify()).detach();
                draft
            })
            .clone();
        let input_focus = draft.input.read(cx).focus_handle(cx).clone();
        let amending = self.amend_for_current_head().is_some();
        let amend_available = self
            .status
            .as_ref()
            .is_some_and(|status| status.head_message.is_some());
        div()
            .id("commit-editor")
            .capture_key_down(cx.listener(move |v, event: &KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                if input_focus.is_focused(window)
                    && stroke.key == "enter"
                    && (stroke.modifiers.control || stroke.modifiers.platform)
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    v.commit_message(window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .when_some(self.last_commit.clone(), |editor, sha| {
                let label = format!(
                    "{} {}",
                    locale::workbench("viewCommit"),
                    sha.chars().take(7).collect::<String>()
                );
                editor.child(
                    div().flex().flex_none().child(
                        crate::ui::button(
                            cx,
                            label,
                            true,
                            cx.listener(move |v, _, _, cx| {
                                v.locate(sha.clone(), cx);
                            }),
                        )
                        .border_color(transparent_black()),
                    ),
                )
            })
            .child(composer::field(
                &draft,
                self.index_write == IndexWrite::Writing || self.generating_message,
                amending,
                window,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("generate-message-tooltip")
                                    .tooltip(|w, cx| {
                                        Tooltip::new(text("messageBox", "generateTitle"))
                                            .build(w, cx)
                                    })
                                    .child(crate::ui::button(
                                        cx,
                                        if self.generating_message {
                                            text("messageBox", "generating")
                                        } else {
                                            text("messageBox", "generate")
                                        },
                                        self.index_write != IndexWrite::Writing
                                            && !self.generating_message,
                                        cx.listener(|view, _, window, cx| {
                                            view.request_commit_message(window, cx)
                                        }),
                                    )),
                            )
                            .when_some(self.previous_message.clone(), |row, previous| {
                                row.child(crate::ui::button(
                                    cx,
                                    text("messageBox", "restoreDraft"),
                                    !self.generating_message,
                                    cx.listener(move |view, _, window, cx| {
                                        view.restore_message(previous.clone(), window, cx);
                                    }),
                                ))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .when(amend_available, |row| {
                                let label = text("amend", "button");
                                let tooltip = if amending {
                                    text("messageBox", "amendTitle")
                                } else {
                                    text("amend", "buttonTitle")
                                };
                                row.child(
                                    div()
                                        .id("amend-button-tooltip")
                                        .tooltip(move |w, cx| Tooltip::new(tooltip).build(w, cx))
                                        .child(crate::ui::button(
                                            cx,
                                            label,
                                            self.index_write != IndexWrite::Writing
                                                && !self.generating_message,
                                            cx.listener(|view, _, w, cx| view.prepare_amend(w, cx)),
                                        )),
                                )
                            })
                            .child(crate::ui::primary(
                                cx,
                                crate::ui::button(
                                    cx,
                                    text(
                                        "messageBox",
                                        if amending { "amendCommit" } else { "commit" },
                                    ),
                                    self.can_commit(cx),
                                    cx.listener(|v, _, window, cx| v.commit_message(window, cx)),
                                ),
                            )),
                    ),
            )
    }
}

fn index_button(
    cx: &App,
    label: &'static str,
    tooltip: &'static str,
    primary: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tip = tooltip.replace("{{action}}", label);
    div()
        .id(label)
        .flex_none()
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
        .child(
            crate::ui::button(cx, label, enabled, on_click)
                .when(primary, |button| crate::ui::primary(cx, button)),
        )
}

impl Render for RepoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.conflicts.read(cx).is_open() {
            let branch = self.status.as_ref().map(|wc| wc.branch.as_str());
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().child(self.conflicts.clone()))
                .child(crate::status::footer(branch, cx));
        }
        let hidden = self.layout.read(cx).sidebar_hidden;
        let focused = self.layout.read(cx).focused;
        if self.file_context.as_ref().is_some_and(|menu| {
            focused || !self.is_context_file(&menu.file) || !self.context_available(window, cx)
        }) {
            self.file_context = None;
        }
        let mut toolbar = crate::ui::workbench_header(&self.layout, cx);
        if hidden {
            toolbar = toolbar
                .child(self.nav_action(Mode::History, true, cx))
                .child(self.nav_action(Mode::Changes, true, cx));
        } else {
            toolbar = toolbar.child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.mode.label()),
            );
        }
        let mut branch = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden();
        if let Some(wc) = &self.status {
            let detached = wc.branch == "(detached)";
            branch = branch
                .border_l_1()
                .border_color(rgb(crate::palette::border()))
                .pl_3()
                .text_size(px(14.))
                .child(branch_mark(
                    if detached {
                        "git-commit-horizontal"
                    } else {
                        "git-branch"
                    },
                    if detached {
                        crate::palette::text_muted()
                    } else {
                        crate::palette::accent()
                    },
                ))
                .child(if detached {
                    div()
                        .truncate()
                        .font(crate::fonts::mono())
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(format!(
                            "detached @ {}",
                            wc.sha.chars().take(7).collect::<String>()
                        ))
                } else {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(crate::palette::text_primary()))
                        .child(wc.branch.clone())
                })
                .when_some(wc.upstream.as_ref(), |row, upstream| {
                    row.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(crate::palette::text_muted()))
                            .child(format!("→ {upstream}")),
                    )
                })
                .when(wc.ahead > 0 && !detached, |row| {
                    row.child(tracking_chip(
                        format!("↑{}", wc.ahead),
                        crate::palette::status_success(),
                    ))
                })
                .when(wc.behind > 0 && !detached, |row| {
                    row.child(tracking_chip(
                        format!("↓{}", wc.behind),
                        crate::palette::status_warning(),
                    ))
                });
        }
        toolbar = toolbar.child(branch);
        if self.mode == Mode::History {
            toolbar = toolbar.child(
                div()
                    .id("search-commits")
                    .role(Role::Button)
                    .aria_label(locale::workbench("search"))
                    .focusable()
                    .tab_stop(true)
                    .h(px(28.))
                    .px_2()
                    .gap_1()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(crate::palette::text_primary()))
                    .hover(|d| d.bg(rgb(crate::palette::secondary())))
                    .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                    .child(branch_mark("search", crate::palette::text_primary()))
                    .child(locale::workbench("search"))
                    .on_click(cx.listener(|v, _, w, cx| {
                        crate::search::open(v.target.clone(), v.history.downgrade(), w, cx)
                    })),
            );
        }
        toolbar = toolbar.child(
            div()
                .id("focus-diff")
                .focusable()
                .tab_stop(true)
                .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                .role(Role::Button)
                .flex()
                .items_center()
                .gap_1()
                .h(px(28.))
                .px_2()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(crate::palette::text_primary()))
                .hover(|d| d.bg(rgb(crate::palette::secondary())))
                .child(branch_mark(
                    if focused { "minimize-2" } else { "maximize-2" },
                    crate::palette::text_primary(),
                ))
                .child(if focused {
                    locale::workbench("restore")
                } else {
                    locale::workbench("focus")
                })
                .on_click(cx.listener(|v, _, _, cx| {
                    v.layout.update(cx, |l, cx| {
                        l.focused = !l.focused;
                        cx.notify();
                    })
                })),
        );
        let content = if self.mode == Mode::History {
            self.history.clone().into_any_element()
        } else {
            if self.write_error.is_some() {
                cx.defer_in(window, |v, window, cx| {
                    if v.poll.is_some()
                        && v.mode == Mode::Changes
                        && let Some(message) = v.write_error.take()
                    {
                        crate::ui::show_error(message, window, cx);
                    }
                });
            }
            let changes = self.changes(window, cx);
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(conflicts::changes_banner(&self.conflicts, cx))
                .child(div().flex_1().min_h_0().child(changes))
                .into_any_element()
        };
        let main = div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(div().flex_1().min_h_0().child(content));
        let health = self
            .health
            .get_or_insert_with(|| {
                cx.new(|cx| crate::health::Panel::new(self.target.clone(), window, cx))
            })
            .clone();
        let body = if hidden {
            main.into_any_element()
        } else {
            let nav = div()
                .size_full()
                .bg(rgb(crate::palette::canvas()))
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("repository-navigation")
                        .role(Role::Navigation)
                        .aria_label("Repository navigation")
                        .py_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .border_b_1()
                        .border_color(rgb(crate::palette::border()))
                        .child(self.nav_action(Mode::History, false, cx))
                        .child(self.nav_action(Mode::Changes, false, cx)),
                )
                .child(
                    div()
                        .id("repository-sidebar-sections")
                        .flex_1()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .overflow_y_scroll()
                        .py_2()
                        .gap_2()
                        .child(health)
                        .child(self.branches.clone())
                        .child(self.stashes.clone())
                        .child(self.tags.clone())
                        .child(self.worktrees.clone())
                        .child(self.submodules.clone())
                        .child(self.remotes.clone())
                        .child(self.reflog.clone()),
                );
            split::panes(Divider::Navigator, &self.layout, nav, main, window, cx).into_any_element()
        };
        let branch = self.status.as_ref().map(|wc| wc.branch.as_str());
        let context_menu = self.file_context.as_ref().map(|menu| {
            let owner = cx.weak_entity();
            let close = owner.clone();
            menu.render(
                move |window, cx| {
                    _ = close.update(cx, |view, cx| view.dismiss_file_context(window, cx));
                },
                move |action, window, cx| {
                    _ = owner.update(cx, |view, cx| view.apply_file_context(action, window, cx));
                },
            )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(body))
            .child(crate::status::footer(branch, cx))
            .children(context_menu)
    }
}

fn branch_mark(name: &str, color: u32) -> impl IntoElement + use<> {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(14.))
        .flex_none()
        .text_color(rgb(color))
}

fn branch_create_target(branch: &str, sha: &str) -> Option<(String, String)> {
    if branch.is_empty() || branch == "(unborn)" || sha.is_empty() {
        return None;
    }
    let name = if branch == "(detached)" {
        sha.chars().take(7).collect()
    } else {
        branch.to_owned()
    };
    Some((sha.to_owned(), name))
}

fn tracking_chip(text: String, color: u32) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .py_0p5()
        .rounded(px(2.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .bg(rgba((color << 8) | 0x26))
        .text_color(rgb(color))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::{FileChange, FileStatusKind, Selection, branch_create_target, reconcile};
    fn file(path: &str, staged: bool) -> FileChange {
        FileChange {
            path: path.into(),
            staged,
            kind: FileStatusKind::Modified,
            old_path: None,
            additions: 0,
            deletions: 0,
        }
    }
    #[test]
    fn refresh_keeps_the_layer_then_tries_neighbours_before_following_a_staged_path() {
        let before = [
            file("a", false),
            file("b", false),
            file("c", false),
            file("b", true),
        ];
        let selected = Selection::from(&before[1]);
        for (after, wanted) in [
            (before.to_vec(), Some(file("b", false))),
            (
                vec![file("a", false), file("b", true), file("c", false)],
                Some(file("c", false)),
            ),
            (
                vec![file("a", false), file("b", true)],
                Some(file("a", false)),
            ),
            (vec![file("b", true)], Some(file("b", true))),
            (vec![], None),
        ] {
            assert_eq!(
                reconcile(&selected, &before, &after),
                wanted.as_ref().map(Selection::from)
            );
        }
    }

    #[test]
    fn a_detached_checkout_can_start_a_branch_at_its_commit() {
        let (sha, name) = branch_create_target("(detached)", "eaeb70eabc").unwrap();
        assert_eq!(sha, "eaeb70eabc");
        assert_eq!(name, "eaeb70e");
        let (sha, name) = branch_create_target("main", "eaeb70eabc").unwrap();
        assert_eq!((sha.as_str(), name.as_str()), ("eaeb70eabc", "main"));
        assert!(branch_create_target("(unborn)", "").is_none());
        assert!(branch_create_target("main", "").is_none());
        assert!(branch_create_target("", "eaeb70eabc").is_none());
    }
}
