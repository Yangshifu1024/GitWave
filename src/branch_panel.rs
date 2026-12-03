use crate::{
    branch_metadata, branch_switch, context_menu, empty,
    history::{Repository, commit_rewrite_dialog, ref_delete},
    locale, push_dialog,
    repository::RepoView,
    status, tag_manager, ui,
};
use gitwave_core::{
    application::{
        branch_checkout::{
            CheckoutBlock, CheckoutChoice, CheckoutPlan, CheckoutPreparation, prepare_checkout,
            prepare_checkout_at_tip, prepare_commit_checkout, rebase::prepare_interactive_rebase,
            reset::prepare_reset,
        },
        tag_management::prepare_tags,
        use_cases::selected_repo_path,
    },
    domain::{
        branch::{BranchInfo, BranchKind},
        error::Result,
    },
    infrastructure::git::{
        history::list_branches,
        remote::{ConfirmedPush, list_remotes, prepare_branch_push_destination},
    },
};
use gpui_kit::{
    base::{Button, ElementExt},
    component::{WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};
use indexmap::IndexMap;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Default)]
pub struct Disclosure {
    pub closed: bool,
    expanded: HashMap<String, bool>,
}

#[derive(Default)]
struct Group {
    roots: Vec<BranchInfo>,
    folders: IndexMap<String, Vec<BranchInfo>>,
}

impl Group {
    fn len(&self) -> usize {
        self.roots.len() + self.folders.values().map(Vec::len).sum::<usize>()
    }

    fn branches(&self) -> impl Iterator<Item = &BranchInfo> {
        self.roots.iter().chain(self.folders.values().flatten())
    }
}

type Groups = IndexMap<Option<String>, Group>;

fn checkout_block_message(reason: CheckoutBlock, source: DialogSource) -> String {
    if matches!(source, DialogSource::History) {
        match reason {
            CheckoutBlock::Merge => return locale::commit_message("menu", "blockedMerge").into(),
            CheckoutBlock::Rebase => return locale::commit_message("menu", "blockedRebase").into(),
            CheckoutBlock::Unmerged => {
                return locale::label(
                    "Resolve the conflicts in the working copy before switching commits.",
                    "切换提交前请先解决工作区冲突。",
                )
                .into();
            }
            CheckoutBlock::Operation => {
                return locale::label(
                    "Finish the current Git operation before switching commits.",
                    "切换提交前请先完成当前 Git 操作。",
                )
                .into();
            }
            CheckoutBlock::Worktree(_) => {}
        }
    }
    match reason {
        CheckoutBlock::Merge => {
            "A merge is in progress. Finish or abort it before switching branches.".into()
        }
        CheckoutBlock::Rebase => {
            "An interactive rebase is paused. Continue or abort it before switching branches."
                .into()
        }
        CheckoutBlock::Worktree(name) => {
            format!("Branch is already checked out in worktree “{name}”.")
        }
        CheckoutBlock::Unmerged => locale::label(
            "Resolve the conflicts in the working copy before switching branches.",
            "切换分支前请先解决工作区冲突。",
        )
        .into(),
        CheckoutBlock::Operation => locale::label(
            "Finish the current Git operation before switching branches.",
            "切换分支前请先完成当前 Git 操作。",
        )
        .into(),
    }
}

fn group_branches(branches: Vec<BranchInfo>) -> Groups {
    let local_names: HashSet<_> = branches
        .iter()
        .filter(|branch| branch.kind == BranchKind::Local)
        .map(|branch| branch.name.clone())
        .collect();
    let mut groups = Groups::new();
    for branch in branches {
        let (remote, display) = match branch.kind {
            BranchKind::Local => (None, branch.name.as_str()),
            BranchKind::Remote => {
                let (remote, short_name) = branch
                    .name
                    .split_once('/')
                    .unwrap_or((&branch.name, &branch.name));
                if local_names.contains(short_name) {
                    continue;
                }
                (Some(remote.to_owned()), short_name)
            }
        };
        let group = groups.entry(remote).or_default();
        if let Some((prefix, _)) = display.split_once('/') {
            group
                .folders
                .entry(prefix.to_owned())
                .or_default()
                .push(branch);
        } else {
            group.roots.push(branch);
        }
    }
    for group in groups.values_mut() {
        group
            .folders
            .sort_by(|a, _, b, _| crate::files::name_collator().compare(a, b));
    }
    groups
}

pub struct Panel {
    target: Repository,
    owner: WeakEntity<RepoView>,
    disclosure: Entity<Disclosure>,
    groups: Groups,
    remotes: Vec<String>,
    selected: Option<(BranchKind, String)>,
    active: bool,
    load: Option<Task<()>>,
    preparing: Option<(DialogSource, Task<()>)>,
    writing: bool,
    error: Option<String>,
    heading_focus: FocusHandle,
    local_group_focus: FocusHandle,
    row_focus: HashMap<(BranchKind, String), FocusHandle>,
    menu: Option<BranchMenu>,
}

#[derive(Clone, Copy)]
pub(crate) enum DialogSource {
    Sidebar,
    History,
}

struct BranchMenu {
    name: String,
    tip: Option<String>,
    source: FocusHandle,
    popup: BranchPopup,
    push_remotes: Vec<String>,
    push_submenu: Option<context_menu::Submenu<BranchAction>>,
}

enum BranchPopup {
    Remote(context_menu::Menu<2>),
    Local(context_menu::Menu<8>),
    LocalOther(context_menu::Menu<11>),
}

#[derive(Clone, Copy)]
enum BranchAction {
    Checkout,
    Push,
    PushRemote(usize),
    Create,
    NewTag,
    Tracking,
    Rename,
    Delete,
    CopyName,
    Merge,
    Rebase,
    InteractiveRebase,
}

impl BranchAction {
    fn item(self, enabled: bool, disabled_hint: Option<&'static str>) -> context_menu::Item<Self> {
        let (label, icon) = match self {
            Self::Checkout => ("menu.checkout", "git-branch"),
            Self::Push | Self::PushRemote(_) => ("menu.pushGeneric", "arrow-up"),
            Self::Create => ("menu.new", "git-branch"),
            Self::NewTag => ("menu.newTag", "tag"),
            Self::Tracking => ("menu.tracking", "link-2"),
            Self::Rename => ("menu.rename", "pencil"),
            Self::Delete => ("delete", "trash"),
            Self::CopyName => ("menu.copyName", "copy"),
            Self::Merge => ("menu.mergeIntoCurrent", "git-merge"),
            Self::Rebase => ("menu.rebaseCurrentOntoThis", "git-pull-request-arrow"),
            Self::InteractiveRebase => ("menu.interactiveRebase", "list-ordered"),
        };
        context_menu::Item {
            action: self,
            label: locale::branches(label).into(),
            icon,
            enabled,
            dangerous: matches!(self, Self::Delete),
            disabled_hint,
            separator_before: matches!(self, Self::Merge),
        }
    }
}

impl Panel {
    pub fn new(
        target: Repository,
        owner: WeakEntity<RepoView>,
        disclosure: Entity<Disclosure>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            target,
            owner,
            disclosure,
            groups: Groups::new(),
            remotes: Vec::new(),
            selected: None,
            active: false,
            load: None,
            preparing: None,
            writing: false,
            error: None,
            heading_focus: cx.focus_handle(),
            local_group_focus: cx.focus_handle(),
            row_focus: HashMap::new(),
            menu: None,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.selected = None;
        self.load = None;
        self.preparing = None;
        self.error = None;
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn update_remotes(&mut self, remotes: Vec<String>, cx: &mut Context<Self>) {
        if self.active && self.remotes != remotes {
            self.remotes = remotes;
            cx.notify();
        }
    }

    pub(crate) fn cancel_history_preparation(&mut self, cx: &mut Context<Self>) {
        if matches!(self.preparing, Some((DialogSource::History, _))) {
            self.preparing = None;
            cx.notify();
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        self.error = None;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            let branches = group_branches(list_branches(&repo)?);
            let remotes = list_remotes(&repo).unwrap_or_default();
            Ok::<_, gitwave_core::domain::error::AppError>((branches, remotes))
        });
        self.load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |panel, cx| {
                panel.load = None;
                match result {
                    Ok((groups, remotes)) => {
                        let mut previous = std::mem::take(&mut panel.row_focus);
                        panel.row_focus = groups
                            .values()
                            .flat_map(Group::branches)
                            .map(|branch| {
                                let key = (branch.kind, branch.name.clone());
                                let focus =
                                    previous.remove(&key).unwrap_or_else(|| cx.focus_handle());
                                (key, focus)
                            })
                            .collect();
                        panel.groups = groups;
                        panel.remotes = remotes;
                        if !panel
                            .groups
                            .values()
                            .flat_map(Group::branches)
                            .any(|branch| panel.is_selected(branch))
                        {
                            panel.selected = panel
                                .groups
                                .values()
                                .flat_map(Group::branches)
                                .find(|branch| branch.is_current)
                                .map(|branch| (branch.kind, branch.name.clone()));
                        }
                        panel.error = None;
                    }
                    Err(error) => panel.error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn is_selected(&self, branch: &BranchInfo) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|(kind, name)| branch.kind == *kind && branch.name == *name)
    }

    fn select(
        &mut self,
        kind: BranchKind,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.active
            || self.load.is_some()
            || self.preparing.is_some()
            || self.writing
            || window.has_active_dialog(cx)
        {
            return;
        }
        let Some(branch) = self
            .groups
            .values()
            .flat_map(Group::branches)
            .find(|branch| branch.kind == kind && branch.name == name)
        else {
            return;
        };
        let oid = branch.last_commit_sha.clone();
        self.selected = Some((kind, branch.name.clone()));
        if !oid.is_empty() {
            _ = self.owner.update(cx, |owner, cx| owner.locate(oid, cx));
        }
        cx.notify();
    }

    pub(crate) fn checkout_idle(&self) -> bool {
        self.active && self.load.is_none() && self.preparing.is_none() && !self.writing
    }

    fn can_checkout(&self, cx: &App) -> bool {
        self.checkout_idle()
            && self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).can_save_stash(cx))
    }

    fn prepare_checkout_action(
        &mut self,
        source: DialogSource,
        requested: String,
        prepare: impl FnOnce(&Repository) -> Result<CheckoutPreparation> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_checkout(cx) || window.has_active_dialog(cx) {
            return;
        }
        let target = self.target.clone();
        let task = cx
            .background_executor()
            .spawn(async move { prepare(&target) });
        let completion = cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |panel, window, cx| {
                panel.preparing = None;
                if !panel.active || window.has_active_dialog(cx) {
                    return;
                }
                match result {
                    Ok(CheckoutPreparation::Current) => {}
                    Ok(CheckoutPreparation::Blocked { local_name, reason }) => {
                        ui::show_scoped_alert(
                            Some(
                                locale::branches("switch.blockedTitle")
                                    .replace("{{name}}", &local_name),
                            ),
                            checkout_block_message(reason, source),
                            match source {
                                DialogSource::Sidebar => locale::branches("ok"),
                                DialogSource::History => locale::commit_message("action", "close"),
                            },
                            &cx.entity(),
                            |panel| panel.active,
                            window,
                            cx,
                        );
                    }
                    Ok(CheckoutPreparation::Ready(plan)) => {
                        let plan = *plan;
                        if plan.change_count() == 0 {
                            panel.apply_checkout(plan, requested, None, cx);
                        } else {
                            branch_switch::open(cx.entity(), plan, requested, window, cx);
                        }
                    }
                    Err(error) => status::notice(locale::app_error(&error), false, cx),
                }
                cx.notify();
            });
        });
        self.preparing = Some((source, completion));
        cx.notify();
    }

    pub(crate) fn checkout_commit(
        &mut self,
        oid: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_checkout_action(
            DialogSource::History,
            oid.chars().take(7).collect(),
            move |target| {
                prepare_commit_checkout(&target.core, &target.workspace, &target.repo, &oid)
            },
            window,
            cx,
        );
    }

    pub(crate) fn checkout(
        &mut self,
        kind: BranchKind,
        name: String,
        source: DialogSource,
        tip: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_checkout_action(
            source,
            name.clone(),
            move |target| match tip {
                Some(tip) => prepare_checkout_at_tip(
                    &target.core,
                    &target.workspace,
                    &target.repo,
                    kind,
                    &name,
                    &tip,
                ),
                None => {
                    prepare_checkout(&target.core, &target.workspace, &target.repo, kind, &name)
                }
            },
            window,
            cx,
        );
    }

    fn open_menu(
        &mut self,
        branch: (BranchKind, String),
        source: FocusHandle,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active && !window.has_active_dialog(cx) {
            _ = self.owner.update(cx, |owner, cx| {
                owner.clear_file_context(cx);
                owner.clear_history_menu(cx);
            });
            let (kind, name) = branch;
            let popup = match kind {
                BranchKind::Remote => {
                    BranchPopup::Remote(context_menu::Menu::open(origin, window, cx))
                }
                BranchKind::Local => {
                    if self
                        .local_branch(&name)
                        .is_some_and(|branch| !branch.is_current)
                    {
                        BranchPopup::LocalOther(context_menu::Menu::open(origin, window, cx))
                    } else {
                        BranchPopup::Local(context_menu::Menu::open(origin, window, cx))
                    }
                }
            };
            let push_remotes = if kind == BranchKind::Local {
                self.remotes.clone()
            } else {
                Vec::new()
            };
            let push_submenu = (push_remotes.len() > 1).then(|| {
                context_menu::Submenu::new(
                    1,
                    push_remotes.iter().enumerate().map(|(index, remote)| {
                        (BranchAction::PushRemote(index), remote.clone().into())
                    }),
                    cx,
                )
            });
            self.menu = Some(BranchMenu {
                tip: self
                    .local_branch(&name)
                    .map(|branch| branch.last_commit_sha.clone()),
                name,
                source,
                popup,
                push_remotes,
                push_submenu,
            });
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub fn clear_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    fn dismiss_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(BranchKind, String, Option<String>)> {
        let menu = self.menu.take()?;
        let kind = match menu.popup {
            BranchPopup::Local(_) | BranchPopup::LocalOther(_) => BranchKind::Local,
            BranchPopup::Remote(_) => BranchKind::Remote,
        };
        menu.source.focus(window, cx);
        cx.notify();
        Some((kind, menu.name, menu.tip))
    }

    fn apply_menu(&mut self, action: BranchAction, window: &mut Window, cx: &mut Context<Self>) {
        let selected_remote = self.menu.as_ref().and_then(|menu| match action {
            BranchAction::Push => match menu.push_remotes.as_slice() {
                [remote] => Some(remote.clone()),
                _ => None,
            },
            BranchAction::PushRemote(index) => menu.push_remotes.get(index).cloned(),
            _ => None,
        });
        let Some((kind, name, tip)) = self.dismiss_menu(window, cx) else {
            return;
        };
        if !self.active || window.has_active_dialog(cx) {
            return;
        }
        match action {
            BranchAction::Checkout => {
                self.checkout(kind, name, DialogSource::Sidebar, None, window, cx)
            }
            BranchAction::Push | BranchAction::PushRemote(_) => {
                if let (Some(remote), Some(tip)) = (selected_remote, tip) {
                    self.open_push(name, tip, remote, window, cx);
                }
            }
            BranchAction::Create => {
                if let Some(branch) = self.local_branch(&name)
                    && !branch.last_commit_sha.is_empty()
                {
                    let tip = branch.last_commit_sha.clone();
                    self.open_metadata(
                        branch_metadata::Kind::Create { tip },
                        name,
                        DialogSource::Sidebar,
                        window,
                        cx,
                    );
                }
            }
            BranchAction::NewTag => {
                if let Some(branch) = self.local_branch(&name)
                    && !branch.last_commit_sha.is_empty()
                {
                    let tip = branch.last_commit_sha.clone();
                    self.open_tags(tip, DialogSource::Sidebar, window, cx);
                }
            }
            BranchAction::Tracking => self.open_metadata(
                branch_metadata::Kind::Tracking,
                name,
                DialogSource::Sidebar,
                window,
                cx,
            ),
            BranchAction::Rename => self.open_metadata(
                branch_metadata::Kind::Rename,
                name,
                DialogSource::Sidebar,
                window,
                cx,
            ),
            BranchAction::Delete => {
                if self
                    .local_branch(&name)
                    .is_some_and(|branch| !branch.is_current)
                {
                    self.open_metadata(
                        branch_metadata::Kind::Delete,
                        name,
                        DialogSource::Sidebar,
                        window,
                        cx,
                    );
                }
            }
            BranchAction::CopyName => ui::copy_and_report(name, cx),
            BranchAction::Merge => {
                if let Some(tip) = tip {
                    self.open_merge(name, tip, window, cx);
                }
            }
            BranchAction::Rebase => {
                if let Some(tip) = tip
                    && self.can_checkout(cx)
                    && self
                        .local_branch(&name)
                        .is_some_and(|branch| !branch.is_current)
                {
                    _ = self
                        .owner
                        .update(cx, |view, cx| view.rebase_onto(name, tip, cx));
                }
            }
            BranchAction::InteractiveRebase => self.open_interactive_rebase(name, window, cx),
        }
    }

    fn local_branch(&self, name: &str) -> Option<&BranchInfo> {
        self.groups
            .get(&None)?
            .branches()
            .find(|branch| branch.name == name)
    }

    fn open_push(
        &mut self,
        branch: String,
        tip: String,
        remote: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.owner.clone();
        self.prepare_dialog(
            DialogSource::Sidebar,
            move |target| {
                let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
                let repo = target.core.open_repo(&path)?;
                let destination = prepare_branch_push_destination(&repo, &remote, &branch, &tip)?;
                Ok(push_dialog::Request {
                    remote,
                    branch,
                    tags: false,
                    force: false,
                    confirmed: ConfirmedPush {
                        tip,
                        tags: Vec::new(),
                    },
                    destination: Some(destination),
                })
            },
            move |request, _, window, cx| {
                if let Some(owner) = owner
                    .upgrade()
                    .filter(|owner| owner.read(cx).can_save_stash(cx))
                {
                    push_dialog::open_branch(owner, request, window, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn open_merge(
        &mut self,
        name: String,
        tip: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_checkout(cx)
            || self
                .local_branch(&name)
                .is_none_or(|branch| branch.is_current)
        {
            return;
        }
        let Some(owner) = self
            .owner
            .upgrade()
            .filter(|owner| !owner.read(cx).is_rebase_paused())
        else {
            return;
        };
        if let Some(current) = owner.read(cx).displayed_branch() {
            crate::merge_dialog::open(owner, self.target.clone(), (name, tip), current, window, cx);
        }
    }

    fn open_interactive_rebase(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .local_branch(&name)
            .is_none_or(|branch| branch.is_current)
            || self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).is_rebase_paused())
        {
            return;
        }
        let owner = self.owner.clone();
        let upstream = name.clone();
        self.prepare_dialog(
            DialogSource::Sidebar,
            move |target| {
                prepare_interactive_rebase(&target.core, &target.workspace, &target.repo, &upstream)
            },
            move |plan, _, window, cx| {
                if let Some(owner) = owner.upgrade() {
                    crate::rebase_dialog::open(owner, name, plan, window, cx);
                }
            },
            window,
            cx,
        );
    }

    fn local_menu_items(
        branch: &BranchInfo,
        remotes: &[String],
        can_write: bool,
    ) -> [context_menu::Item<BranchAction>; 8] {
        let current = branch.is_current;
        let mut push = BranchAction::Push.item(
            can_write && !branch.last_commit_sha.is_empty() && !remotes.is_empty(),
            None,
        );
        if let [remote] = remotes {
            push.label = locale::branch_message("menu.push", &[("remote", remote)]).into();
        }
        [
            BranchAction::Checkout.item(
                can_write && !current,
                current.then(|| locale::branches("guard.current")),
            ),
            push,
            BranchAction::Create.item(can_write && !branch.last_commit_sha.is_empty(), None),
            BranchAction::NewTag.item(can_write && !branch.last_commit_sha.is_empty(), None),
            BranchAction::Tracking.item(can_write, None),
            BranchAction::Rename.item(can_write, None),
            BranchAction::Delete.item(
                can_write && !current,
                current.then(|| locale::branches("guard.currentBranch")),
            ),
            BranchAction::CopyName.item(true, None),
        ]
    }

    pub fn render_menu(
        &self,
        owner: WeakEntity<Self>,
        can_write: bool,
        rebase_paused: bool,
    ) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let can_write = self.checkout_idle() && can_write;
        let close_owner = owner.clone();
        let close = move |window: &mut Window, cx: &mut App| {
            _ = close_owner.update(cx, |panel, cx| panel.dismiss_menu(window, cx));
        };
        let apply = move |action, window: &mut Window, cx: &mut App| {
            _ = owner.update(cx, |panel, cx| panel.apply_menu(action, window, cx));
        };
        let label = menu.name.clone().into();
        Some(match &menu.popup {
            BranchPopup::Remote(popup) => popup.render(
                "remote-branch-context-menu",
                label,
                [
                    BranchAction::Checkout.item(can_write, None),
                    BranchAction::CopyName.item(true, None),
                ],
                close,
                apply,
            ),
            BranchPopup::Local(popup) => {
                let branch = self.local_branch(&menu.name)?;
                popup.render_with_submenu(
                    "local-branch-context-menu",
                    label,
                    Self::local_menu_items(branch, &menu.push_remotes, can_write),
                    menu.push_submenu.as_ref(),
                    close,
                    apply,
                )
            }
            BranchPopup::LocalOther(popup) => {
                let branch = self.local_branch(&menu.name)?;
                let [checkout, push, create, tag, tracking, rename, delete, copy] =
                    Self::local_menu_items(branch, &menu.push_remotes, can_write);
                let can_merge_or_rebase = can_write
                    && !branch.is_current
                    && !rebase_paused
                    && menu.tip.as_ref().is_some_and(|tip| !tip.is_empty());
                popup.render_with_submenu(
                    "local-branch-context-menu",
                    label,
                    [
                        checkout,
                        push,
                        create,
                        tag,
                        tracking,
                        rename,
                        delete,
                        copy,
                        BranchAction::Merge.item(can_merge_or_rebase, None),
                        BranchAction::Rebase.item(can_merge_or_rebase, None),
                        BranchAction::InteractiveRebase
                            .item(can_write && !branch.is_current && !rebase_paused, None),
                    ],
                    menu.push_submenu.as_ref(),
                    close,
                    apply,
                )
            }
        })
    }

    pub(crate) fn open_tags(
        &mut self,
        tip: String,
        source: DialogSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.owner.clone();
        let action_target = self.target.clone();
        self.prepare_dialog(
            source,
            move |target| prepare_tags(&target.core, &target.workspace, &target.repo, &tip),
            move |plan, _, window, cx| {
                if let Some(owner) = owner.upgrade() {
                    tag_manager::open(&owner, action_target, plan, window, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn open_ref_delete(
        &mut self,
        kind: ref_delete::Kind,
        name: String,
        tip: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.owner.clone();
        let destination = self.target.clone();
        self.prepare_dialog(
            DialogSource::History,
            move |target| kind.prepare(target, name, &tip),
            move |plan, _, window, cx| {
                if let Some(owner) = owner.upgrade().filter(|owner| {
                    let owner = owner.read(cx);
                    owner.shows_history() && owner.can_save_stash(cx)
                }) {
                    ref_delete::open(owner, destination, plan, window, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn open_reset(
        &mut self,
        branch: String,
        oid: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.owner.clone();
        self.prepare_dialog(
            DialogSource::History,
            move |target| {
                prepare_reset(&target.core, &target.workspace, &target.repo, &branch, &oid)
            },
            move |plan, _, window, cx| {
                if let Some(owner) = owner.upgrade() {
                    crate::history::reset_dialog::open(owner, plan, window, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn open_rewrite(
        &mut self,
        operation: commit_rewrite_dialog::Operation,
        oid: String,
        subject: String,
        close_on_error: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.owner.clone();
        let confirmation = commit_rewrite_dialog::Confirmation {
            operation,
            short: oid.chars().take(7).collect(),
            subject,
            close_on_error,
        };
        self.prepare_dialog(
            DialogSource::History,
            move |target| operation.prepare(target, &oid),
            move |plan, _, window, cx| {
                if let Some(owner) = owner
                    .upgrade()
                    .filter(|owner| owner.read(cx).shows_history())
                {
                    commit_rewrite_dialog::open(owner, plan, confirmation, window, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn open_metadata(
        &mut self,
        kind: branch_metadata::Kind,
        name: String,
        source: DialogSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_dialog(
            source,
            move |target| kind.prepare(target, &name),
            |plan, panel, window, cx| branch_metadata::open(panel, plan, window, cx),
            window,
            cx,
        );
    }

    fn prepare_dialog<T: Send + 'static>(
        &mut self,
        source: DialogSource,
        prepare: impl FnOnce(&Repository) -> Result<T> + Send + 'static,
        open: impl FnOnce(T, &Entity<Panel>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_checkout(cx) {
            return;
        }
        let target = self.target.clone();
        let task = cx
            .background_executor()
            .spawn(async move { prepare(&target) });
        let completion = cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |panel, window, cx| {
                panel.preparing = None;
                if panel.active && !window.has_active_dialog(cx) {
                    match result {
                        Ok(plan) => open(plan, &cx.entity(), window, cx),
                        Err(error) => status::notice(locale::app_error(&error), false, cx),
                    }
                }
                cx.notify();
            });
        });
        self.preparing = Some((source, completion));
        cx.notify();
    }

    pub(crate) fn start_metadata_write(
        &mut self,
        request: branch_metadata::Request,
        cx: &mut Context<Self>,
    ) -> Option<(
        Repository,
        Task<gitwave_core::domain::error::Result<branch_metadata::WriteOutcome>>,
    )> {
        if !self.checkout_idle()
            || !self
                .owner
                .update(cx, |owner, cx| owner.begin_branch_metadata(cx))
                .unwrap_or(false)
        {
            return None;
        }
        self.writing = true;
        cx.notify();
        let target = self.target.clone();
        let operation_target = target.clone();
        let task = cx
            .background_executor()
            .spawn(async move { request.apply(&operation_target) });
        Some((target, task))
    }

    pub(crate) fn finish_metadata_write(
        &mut self,
        request: &branch_metadata::Request,
        result: &gitwave_core::domain::error::Result<branch_metadata::WriteOutcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.writing = false;
        let succeeded = result.is_ok();
        let deleted = request.deleted();
        _ = self.owner.update(cx, |owner, cx| {
            owner.finish_branch_metadata(succeeded, cx);
            if deleted.is_some() {
                owner.record_branch_deletion(result, cx);
            }
        });
        if succeeded {
            if let Some(name) = deleted
                && self.active
                && self
                    .row_focus
                    .get(&(BranchKind::Local, name.to_owned()))
                    .is_some_and(|focus| focus.is_focused(window))
            {
                if self.groups.get(&None).is_some_and(|group| group.len() > 1) {
                    self.local_group_focus.focus(window, cx);
                } else {
                    self.heading_focus.focus(window, cx);
                }
            }
            if let Some((old, new)) = request.renamed()
                && self
                    .selected
                    .as_ref()
                    .is_some_and(|(kind, name)| *kind == BranchKind::Local && name == old)
            {
                self.selected = Some((BranchKind::Local, new.to_owned()));
            }
            self.refresh(cx);
        }
        cx.notify();
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn apply_checkout(
        &mut self,
        plan: CheckoutPlan,
        requested: String,
        choice: Option<CheckoutChoice>,
        cx: &mut Context<Self>,
    ) {
        if self.active && !self.writing {
            self.writing = self
                .owner
                .update(cx, |owner, cx| owner.checkout(plan, requested, choice, cx))
                .unwrap_or(false);
            cx.notify();
        }
    }

    pub fn finish_checkout(&mut self, cx: &mut Context<Self>) {
        self.writing = false;
        cx.notify();
    }

    pub fn reveal_checkout(&mut self, name: String, cx: &mut Context<Self>) {
        if self.active {
            self.disclosure.update(cx, |state, _| {
                state.expanded.insert(String::new(), true);
                if let Some((folder, _)) = name.split_once('/') {
                    state.expanded.insert(format!("/{folder}"), true);
                }
            });
            self.selected = Some((BranchKind::Local, name));
            self.refresh(cx);
        }
    }

    fn disclosure_button(
        &self,
        key: String,
        label: String,
        count: usize,
        open: bool,
        folder: bool,
        cx: &Context<Self>,
    ) -> Button {
        let color = if folder {
            rgb(crate::palette::text_secondary())
        } else {
            rgb(crate::palette::text_muted())
        };
        let accessible_label = format!("{label} ({count})");
        Button::new(SharedString::from(format!("branch-group/{key}")))
            .accessibility_label(accessible_label)
            .aria_expanded(open)
            .when(key.is_empty(), |button| {
                button.track_focus(&self.local_group_focus)
            })
            .w_full()
            .h(px(if key.is_empty() { 30. } else { 32. }))
            .pb(px(if key.is_empty() { 4. } else { 2. }))
            .pr_3()
            .pl(px(if folder { 24. } else { 12. }))
            .flex()
            .justify_start()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(color)
            .hover(|button| button.text_color(rgb(crate::palette::text_primary())))
            // The web group header stays transparent when focused. A fixed
            // blue stayed #dbeaf7 under Tide and covered the sidebar.
            .child(
                svg()
                    .path(if open {
                        "icons/chevron-down.svg"
                    } else {
                        "icons/chevron-right.svg"
                    })
                    .size(px(if folder { 10. } else { 12. }))
                    .flex_none()
                    .text_color(color),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(if folder {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::SEMIBOLD
                    })
                    .child(label),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(format!("({count})")),
            )
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.disclosure.update(cx, |state, _| {
                    state.expanded.insert(key.clone(), !open);
                });
                cx.notify();
            }))
    }

    fn row(
        &self,
        branch: &BranchInfo,
        indented: bool,
        tooltips: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.is_selected(branch);
        let kind = branch.kind;
        let name = branch.name.clone();
        let key_name = name.clone();
        let menu_name = name.clone();
        let row_focus = self.row_focus.get(&(kind, name.clone())).cloned();
        let keyboard_origin = row_focus
            .as_ref()
            .map(|_| Rc::new(Cell::new(Point::default())));
        let key_context = row_focus.clone().zip(keyboard_origin.clone());
        let display = match kind {
            BranchKind::Local => branch.name.as_str(),
            BranchKind::Remote => branch
                .name
                .split_once('/')
                .map_or(branch.name.as_str(), |(_, short)| short),
        };
        let display = if indented {
            display.split_once('/').map_or(display, |(_, short)| short)
        } else {
            display
        };
        let tooltip = [
            Some(branch.name.as_str()),
            branch.upstream.as_deref(),
            (!branch.last_commit_sha.is_empty()).then_some(branch.last_commit_sha.as_str()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
        div()
            .id(SharedString::from(format!("branch-row/{kind:?}/{name}")))
            .role(Role::Button)
            .aria_label(name.clone())
            .aria_selected(selected)
            .focusable()
            .when_some(row_focus.as_ref(), |row, focus| row.track_focus(focus))
            .tab_stop(true)
            .cursor_pointer()
            .h(px(if selected { 40. } else { 32. }))
            .flex()
            .items_center()
            .gap_2()
            .pl(px(if indented { 32. } else { 16. }))
            .pr_3()
            .border_l(px(3.))
            .border_color(if selected {
                rgb(crate::palette::accent()).into()
            } else {
                transparent_black()
            })
            .when(selected, |row| row.bg(rgb(crate::palette::selection())))
            .hover(move |row| {
                row.bg(if selected {
                    rgb(crate::palette::selection_hover())
                } else {
                    rgb(crate::palette::elevated())
                })
            })
            // The web branch row paints no keyboard fill. A fixed blue stayed
            // #dbeaf7 under Tide and covered the sidebar or the selection.
            .child(
                svg()
                    .path("icons/git-branch.svg")
                    .size(px(14.))
                    .flex_none()
                    .text_color(if kind == BranchKind::Local {
                        rgb(crate::palette::text_secondary())
                    } else {
                        rgb(crate::palette::text_muted())
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("branch-name")
                            .truncate()
                            .when(tooltips, |name| {
                                name.tooltip(move |window, cx| {
                                    Tooltip::new(tooltip.clone()).build(window, cx)
                                })
                            })
                            .text_size(px(13.))
                            .line_height(px(16.))
                            .when(selected || branch.is_current, |name| {
                                name.font_weight(FontWeight::MEDIUM)
                            })
                            .text_color(if selected || branch.is_current {
                                rgb(crate::palette::text_primary())
                            } else {
                                rgb(crate::palette::text_secondary())
                            })
                            .child(display.to_owned()),
                    )
                    .when(selected, |body| body.child(metadata(branch, tooltips))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(
                        (branch.ahead > 0)
                            .then(|| count_badge(format!("↑{}", branch.ahead), 0x2bc568)),
                    )
                    .children(
                        (branch.behind > 0)
                            .then(|| count_badge(format!("↓{}", branch.behind), 0xe2a12f)),
                    )
                    .children(branch.is_current.then(|| {
                        div()
                            .id("current-branch")
                            .when(tooltips, |head| {
                                head.tooltip(|window, cx| {
                                    Tooltip::new(locale::branches("row.current")).build(window, cx)
                                })
                            })
                            .text_size(px(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(crate::palette::accent()))
                            .child("HEAD")
                    })),
            )
            .when_some(keyboard_origin, |row, origin| {
                row.on_prepaint(move |bounds, _, _| {
                    origin.set(point(bounds.left() + px(12.), bounds.bottom() - px(1.)));
                })
            })
            .when_some(row_focus, |row, focus| {
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |panel, event: &MouseDownEvent, window, cx| {
                        panel.open_menu(
                            (kind, menu_name.clone()),
                            focus.clone(),
                            event.position,
                            window,
                            cx,
                        );
                    }),
                )
            })
            .on_click(cx.listener(move |panel, event: &ClickEvent, window, cx| {
                panel.select(kind, &name, window, cx);
                if event.click_count() == 2 {
                    panel.checkout(kind, name.clone(), DialogSource::Sidebar, None, window, cx);
                }
            }))
            .on_key_down(cx.listener(move |panel, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if ((key == "f10" && event.keystroke.modifiers.shift)
                    || matches!(key, "menu" | "context-menu"))
                    && let Some((focus, origin)) = &key_context
                    && focus.is_focused(window)
                {
                    panel.open_menu(
                        (kind, key_name.clone()),
                        focus.clone(),
                        origin.get(),
                        window,
                        cx,
                    );
                    return;
                }
                if key == "enter" {
                    cx.stop_propagation();
                    panel.select(kind, &key_name, window, cx);
                }
            }))
    }

    fn group(
        &self,
        remote: Option<&str>,
        group: &Group,
        state: &Disclosure,
        tooltips: bool,
        cx: &Context<Self>,
    ) -> Div {
        let key = remote.unwrap_or_default();
        let open = state.expanded.get(key).copied().unwrap_or(remote.is_none());
        let label = remote.unwrap_or(locale::branches("list.localGroup"));
        div()
            .when(remote.is_some(), |group| group.mt_2())
            .child(self.disclosure_button(
                key.to_owned(),
                label.to_uppercase(),
                group.len(),
                open,
                false,
                cx,
            ))
            .when(open, |body| {
                body.children(
                    group
                        .roots
                        .iter()
                        .map(|branch| self.row(branch, false, tooltips, cx)),
                )
                .children(group.folders.iter().map(|(folder, branches)| {
                    let folder_key = format!("{key}/{folder}");
                    let open =
                        state.expanded.get(&folder_key).copied().unwrap_or_else(|| {
                            branches.iter().any(|branch| self.is_selected(branch))
                        });
                    div()
                        .child(self.disclosure_button(
                            folder_key,
                            folder.clone(),
                            branches.len(),
                            open,
                            true,
                            cx,
                        ))
                        .when(open, |folder| {
                            folder.children(
                                branches
                                    .iter()
                                    .map(|branch| self.row(branch, true, tooltips, cx)),
                            )
                        })
                }))
            })
    }
}

fn metadata(branch: &BranchInfo, tooltips: bool) -> Stateful<Div> {
    let mut element = div()
        .id("branch-tip")
        .h(px(16.))
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(rgb(crate::palette::text_muted()));
    if let Some(upstream) = &branch.upstream {
        let tooltip = upstream.clone();
        element = element
            .when(tooltips, |tip| {
                tip.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .child(
                svg()
                    .path("icons/arrow-right.svg")
                    .size(px(10.))
                    .flex_none()
                    .text_color(rgb(crate::palette::text_muted())),
            )
            .child(div().min_w_0().truncate().child(upstream.clone()));
    } else if !branch.last_commit_sha.is_empty() {
        let oid = branch.last_commit_sha.clone();
        let timestamp = branch.last_commit_time;
        element = element
            .when(tooltips, |tip| {
                tip.tooltip(move |window, cx| {
                    let label = (timestamp > 0)
                        .then(|| crate::history_time::absolute_timestamp(timestamp))
                        .flatten()
                        .map_or_else(|| oid.clone(), |time| format!("{oid} · {time}"));
                    Tooltip::new(label).build(window, cx)
                })
            })
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .font(crate::fonts::mono())
                            .child(branch.last_commit_sha.chars().take(7).collect::<String>()),
                    )
                    .children((branch.last_commit_time > 0).then(|| {
                        let date = crate::history_time::label(
                            branch.last_commit_time,
                            chrono::Utc::now().timestamp(),
                            crate::commit_header::chinese_ui(),
                        );
                        format!("· {date}")
                    })),
            );
    }
    element
}

fn count_badge(text: String, color: u32) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded(px(2.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .bg(rgba((color << 8) | 0x26))
        .text_color(rgb(color))
        .child(text)
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.has_active_dialog(cx) {
            self.menu = None;
        }
        if self.active && self.error.is_some() && !window.has_active_dialog(cx) {
            cx.defer_in(window, |panel, window, cx| {
                if panel.active
                    && !window.has_active_dialog(cx)
                    && let Some(error) = panel.error.take()
                {
                    crate::ui::show_scoped_error(
                        error,
                        &cx.entity(),
                        |panel| panel.active,
                        window,
                        cx,
                    );
                }
            });
        }
        let label = locale::branches("title");
        let tooltips = self.preparing.is_none()
            && !self.writing
            && self.menu.is_none()
            && !window.has_active_dialog(cx);
        let state = self.disclosure.read(cx);
        let expanded = !state.closed;
        div()
            .flex()
            .flex_col()
            .min_h(px(28.))
            .child(empty::disclosure(
                label,
                expanded,
                Some(&self.heading_focus),
                cx.listener(|panel, _, _, cx| {
                    panel
                        .disclosure
                        .update(cx, |state, _| state.closed = !state.closed);
                    cx.notify();
                }),
            ))
            .when(expanded, |body| {
                body.child(
                    div()
                        .id("branches")
                        .role(Role::Region)
                        .aria_label(label)
                        .min_h_0()
                        .overflow_y_scroll()
                        .when(self.groups.is_empty(), |content| {
                            if self.load.is_some() {
                                content.child(div().h(px(32.)))
                            } else {
                                content.child(
                                    div()
                                        .px_3()
                                        .py_6()
                                        .text_center()
                                        .text_size(px(14.))
                                        .text_color(rgb(crate::palette::text_muted()))
                                        .child(locale::branches("list.empty")),
                                )
                            }
                        })
                        .children(self.groups.iter().map(|(remote, group)| {
                            self.group(remote.as_deref(), group, state, tooltips, cx)
                        })),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{BranchInfo, BranchKind, group_branches};

    #[test]
    fn sidebar_hides_matching_remote_tips_and_keeps_one_folder_level() {
        let branch = |name: &str, kind| BranchInfo {
            name: name.into(),
            kind,
            is_current: name == "main",
            upstream: None,
            ahead: 0,
            behind: 0,
            last_commit_sha: String::new(),
            last_commit_time: 0,
        };
        let groups = group_branches(vec![
            branch("feature/login/nested", BranchKind::Local),
            branch("main", BranchKind::Local),
            branch("origin/main", BranchKind::Remote),
            branch("origin/team/topic", BranchKind::Remote),
            branch("origin/feature/login/nested", BranchKind::Remote),
            branch("upstream/other", BranchKind::Remote),
        ]);
        let local = &groups[&None];
        assert_eq!(local.len(), 2);
        assert!(local.roots[0].is_current);
        assert_eq!(local.folders["feature"][0].name, "feature/login/nested");
        let origin = &groups[&Some("origin".into())];
        assert_eq!(origin.len(), 1);
        assert_eq!(origin.folders["team"][0].name, "origin/team/topic");
        assert_eq!(
            groups[&Some("upstream".into())].roots[0].name,
            "upstream/other"
        );
    }
}
