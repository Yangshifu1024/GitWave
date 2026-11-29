//! Native navigation and working copy for one pinned Workspace repository.
use crate::{
    diff::{self, Patch},
    file_selection::FileGroup,
    history::{History, Repository, icon},
    split::{self, Divider, Layout},
};
use gitwave_core::{
    application::use_cases::{DiffPreviewRequest, get_diff_preview, selected_repo_path},
    domain::working_copy::{FileChange, FileStatusKind, WorkingCopy},
    infrastructure::git::working_copy,
};
use gpui_kit::{prelude::*, *};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    History,
    Changes,
}
impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Changes => "Changes",
        }
    }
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

pub struct RepoView {
    target: Repository,
    history: Entity<History>,
    layout: Entity<Layout>,
    mode: Mode,
    status: Option<WorkingCopy>,
    status_error: Option<String>,
    refreshing: bool,
    poll: Option<Task<()>>,
    groups: [FileGroup; 2],
    file_count: usize,
    selected: Option<Selection>,
    patch: Option<Arc<Patch>>,
    patch_error: Option<String>,
    patch_request: u64,
    loading_patch: bool,
    side_by_side: bool,
}

impl RepoView {
    pub fn new(target: Repository, layout: Entity<Layout>, cx: &mut Context<Self>) -> Self {
        cx.observe(&layout, |_, _, cx| cx.notify()).detach();
        let history = cx.new(|cx| History::new(target.clone(), layout.clone(), cx));
        Self {
            target,
            history,
            layout,
            mode: Mode::History,
            status: None,
            refreshing: false,
            poll: None,
            groups: Default::default(),
            file_count: 0,
            status_error: None,
            selected: None,
            patch: None,
            patch_error: None,
            patch_request: 0,
            loading_patch: false,
            side_by_side: false,
        }
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.poll = None;
        self.history.update(cx, |v, cx| v.reset_inspector(cx));
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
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
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            working_copy::status(&target.core.open_repo(&path)?, &target.repo)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                v.refreshing = false;
                match result {
                    Ok(status) => {
                        let selected = v.selected.as_ref().and_then(|s| {
                            reconcile(
                                s,
                                v.status.as_ref().map_or(&[], |wc| wc.files.as_slice()),
                                &status.files,
                            )
                        });
                        if v.status.as_ref() != Some(&status) {
                            v.history.update(cx, |h, cx| h.update_head(&status, cx));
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
                            || (v.poll.is_some() && v.mode == Mode::Changes && !v.loading_patch)
                        {
                            v.select(selected, cx);
                        }
                    }
                    Err(e) => {
                        v.status_error = Some(e.to_string());
                        v.patch_request += 1;
                        v.loading_patch = false;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, selected: Option<Selection>, cx: &mut Context<Self>) {
        self.patch_request += 1;
        let id = self.patch_request;
        if self.selected != selected {
            self.patch = None;
        }
        self.selected = selected.clone();
        self.loading_patch = false;
        self.patch_error = None;
        cx.notify();
        let Some(file) = selected.filter(|_| self.mode == Mode::Changes) else {
            return;
        };
        self.loading_patch = true;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            let req = DiffPreviewRequest {
                path: Some(file.path),
                staged: Some(file.staged),
                commit_oid: None,
                compare: None,
                stash_oid: None,
                expanded: false,
            };
            get_diff_preview(&target.core, &target.workspace, &target.repo, &req)
                .map(|p| Arc::new(Patch::from(p)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                if v.patch_request != id {
                    return;
                }
                v.loading_patch = false;
                match result {
                    Ok(patch) => v.patch = Some(patch),
                    Err(e) => v.patch_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn navigate(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.layout.update(cx, |l, cx| {
            l.focused = false;
            cx.notify();
        });
        if mode == Mode::Changes {
            self.refresh(cx);
        }
        cx.notify();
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
            .id(mode.label())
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
            .hover(|d| d.bg(rgb(0xdfdfe1)))
            .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)));
        button
            .when(!compact, |d| {
                d.border_l(px(3.))
                    .border_color(if selected {
                        rgb(0x0485f7).into()
                    } else {
                        transparent_black()
                    })
                    .child(icon(
                        if mode == Mode::History {
                            "rotate-ccw-clock"
                        } else {
                            "file-diff"
                        },
                        16.,
                    ))
            })
            .when(selected, |d| {
                d.bg(rgb(0xd5e2ef)).font_weight(FontWeight::MEDIUM)
            })
            .child(div().flex_1().child(mode.label()))
            .when(!compact && mode == Mode::Changes, |d| {
                d.when_some(count, |d, c| d.child(c.to_string()))
            })
            .on_click(cx.listener(move |v, _, _, cx| v.navigate(mode, cx)))
    }

    fn diff(&self, cx: &Context<Self>) -> AnyElement {
        if let Some(error) = &self.patch_error {
            return div()
                .p_3()
                .child(error.clone())
                .child(
                    div()
                        .id("retry-diff")
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                        .child("Retry")
                        .on_click(cx.listener(|v, _, _, cx| v.select(v.selected.clone(), cx))),
                )
                .into_any_element();
        }
        match (&self.selected, &self.patch) {
            (Some(file), Some(patch)) => diff::viewer(
                patch,
                file.path.clone(),
                Some(file.staged),
                self.side_by_side,
                cx.listener(|v, _, _, cx| {
                    v.side_by_side = !v.side_by_side;
                    cx.notify();
                }),
            ),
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

    fn changes(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(e) = &self.status_error {
            return div()
                .p_3()
                .child(e.clone())
                .child(
                    div()
                        .id("retry-status")
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                        .child("Retry")
                        .on_click(cx.listener(|v, _, _, cx| v.refresh(cx))),
                )
                .into_any_element();
        }
        let Some(wc) = &self.status else {
            return div().p_3().child("Loading…").into_any_element();
        };
        let diff = self.diff(cx);
        if self.layout.read(cx).focused {
            return diff;
        }
        let mut files = div().size_full().flex().flex_col();
        for staged in [false, true] {
            let group: Vec<_> = wc.files.iter().filter(|f| f.staged == staged).collect();
            let name = if staged { "Staged" } else { "Unstaged" };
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
                list = list.child(div().px_2().py_1().child(if staged {
                    "No staged changes"
                } else {
                    "No unstaged changes"
                }));
            }
            for file in &group {
                let selected = Selection::from(*file);
                let keyboard = selected.clone();
                let (letter, tint) = match file.kind {
                    FileStatusKind::Added => ("A", 0x22834c),
                    FileStatusKind::Modified => ("M", 0xa96b12),
                    FileStatusKind::Deleted => ("D", 0xc53e51),
                    FileStatusKind::Renamed => ("R", 0x158c93),
                    FileStatusKind::Copied => ("C", 0x158c93),
                    FileStatusKind::Untracked => ("?", 0x737378),
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("{name}/{}", file.path)))
                        .role(Role::ListBoxOption)
                        .aria_selected(state.marked.contains(&file.path))
                        .aria_label(file.path.clone())
                        .track_focus(
                            &state
                                .handle(&file.path)
                                .clone()
                                .tab_stop(state.tab_stop(&file.path)),
                        )
                        .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .border_l(px(3.))
                        .border_color(transparent_black())
                        .when(
                            self.selected.as_ref() == Some(&selected)
                                || state.marked.contains(&file.path),
                            |d| d.border_color(rgb(0x0485f7)),
                        )
                        .when(state.marked.contains(&file.path), |d| {
                            d.bg(rgb(0xdcebf7)).font_weight(FontWeight::MEDIUM)
                        })
                        .child(
                            div()
                                .font(crate::fonts::mono())
                                .text_size(px(12.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(tint))
                                .child(letter),
                        )
                        .child(div().min_w_0().truncate().child(file.path.clone()))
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
                            let mods = e.keystroke.modifiers;
                            let key = e.keystroke.key.as_str();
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
                            } else if key == "a" && !mods.shift && (mods.control || mods.platform) {
                                group.mark_all();
                            } else {
                                return;
                            }
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        })),
                );
            }
            files = files
                .child(
                    div()
                        .px_2()
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .border_b_1()
                        .border_color(rgb(0xdbdbdd))
                        .child(format!("{name} ({})", group.len())),
                )
                .child(list);
        }
        split::panes(Divider::ChangesFiles, &self.layout, files, diff, window, cx)
            .into_any_element()
    }
}

impl Render for RepoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hidden = self.layout.read(cx).sidebar_hidden;
        let focused = self.layout.read(cx).focused;
        let mut toolbar = div()
            .flex_none()
            .h(px(40.))
            .px_2()
            .gap_2()
            .flex()
            .items_center()
            .bg(rgb(0xf5f5f6))
            .border_b_1()
            .border_color(rgb(0xdbdbdd))
            .child(
                div()
                    .id("toggle-sidebar")
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                    .role(Role::Button)
                    .aria_label("Toggle navigator")
                    .p_1()
                    .child(icon(
                        if hidden {
                            "panel-left-open"
                        } else {
                            "panel-left-close"
                        },
                        16.,
                    ))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.layout.update(cx, |l, cx| {
                            l.sidebar_hidden = !l.sidebar_hidden;
                            cx.notify();
                        })
                    })),
            );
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
            branch = branch
                .border_l_1()
                .border_color(rgb(0xdbdbdd))
                .pl_3()
                .child(icon("git-branch", 14.))
                .child(if wc.branch == "(detached)" {
                    div().truncate().font(crate::fonts::mono()).child(format!(
                        "detached @ {}",
                        wc.sha.chars().take(7).collect::<String>()
                    ))
                } else {
                    div().truncate().child(wc.branch.clone())
                })
                .when_some(wc.upstream.as_ref(), |d, u| {
                    d.child(div().truncate().child(format!("→ {u}")))
                })
                .when(wc.ahead > 0, |d| d.child(format!("↑{}", wc.ahead)))
                .when(wc.behind > 0, |d| d.child(format!("↓{}", wc.behind)));
        }
        toolbar = toolbar.child(branch);
        if self.mode == Mode::History {
            toolbar = toolbar.child(
                div()
                    .id("search-commits")
                    .role(Role::Button)
                    .aria_label("Search commits")
                    .focusable()
                    .tab_stop(true)
                    .h(px(28.))
                    .px_2()
                    .gap_1()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .hover(|d| d.bg(rgb(0xdfdfdf)))
                    .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                    .child(icon("search", 14.))
                    .child("Search commits")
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
                .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                .role(Role::Button)
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .child(icon(if focused { "minimize-2" } else { "maximize-2" }, 14.))
                .child(if focused {
                    "Restore layout"
                } else {
                    "Focus diff"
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
            self.changes(window, cx)
        };
        let main = div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(div().flex_1().min_h_0().child(content));
        let body = if hidden {
            main.into_any_element()
        } else {
            let nav = div().size_full().bg(rgb(0xececee)).child(
                div()
                    .id("repository-navigation")
                    .role(Role::Navigation)
                    .aria_label("Repository navigation")
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .border_b_1()
                    .border_color(rgb(0xdbdbdd))
                    .child(self.nav_action(Mode::History, false, cx))
                    .child(self.nav_action(Mode::Changes, false, cx)),
            );
            split::panes(Divider::Navigator, &self.layout, nav, main, window, cx).into_any_element()
        };
        let mut footer = div()
            .h(px(32.))
            .flex_none()
            .px_2()
            .gap_2()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(rgb(0xdbdbdd))
            .bg(rgb(0xececee));
        if let Some(wc) = &self.status {
            footer = footer
                .child(icon("git-branch", 14.))
                .child(wc.branch.clone());
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(body))
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::{FileChange, FileStatusKind, Selection, reconcile};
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
}
