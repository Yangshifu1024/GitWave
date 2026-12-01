//! Sidebar list of the repository's linked worktrees.
use crate::{
    history::{Repository, icon},
    locale,
};
use gitwave_core::{
    application::use_cases::{add_local_repo, list_worktrees_in_repo, remove_worktree_in_repo},
    domain::worktree::WorktreeInfo,
};
use gpui_kit::{base::Button, component::tooltip::Tooltip, prelude::*, *};

pub(crate) struct SectionState {
    multi: Option<bool>,
    expanded: bool,
}

impl SectionState {
    pub(crate) fn new() -> Self {
        Self {
            multi: None,
            expanded: false,
        }
    }

    pub(crate) fn observe(&mut self, count: usize) {
        let multi = count > 1;
        if self.multi != Some(multi) {
            self.multi = Some(multi);
            self.expanded = multi;
        }
    }

    pub(crate) fn toggle(&mut self) {
        self.expanded = !self.expanded;
    }

    pub(crate) fn expanded(&self) -> bool {
        self.expanded
    }
}

pub(crate) fn linked_actions(is_main: bool) -> bool {
    !is_main
}

pub(crate) fn same_checkout(left: &str, right: &str) -> bool {
    checkout_key(left) == checkout_key(right)
}

/// First Workspace row that is this checkout and can be opened.
/// A Missing row with the same path does not hide a later usable one.
pub(crate) fn usable_checkout_index<'a>(
    repos: impl IntoIterator<Item = (gitwave_core::domain::workspace::RepoStatus, &'a str)>,
    path: &str,
) -> Option<usize> {
    use gitwave_core::domain::workspace::RepoStatus;
    repos.into_iter().position(|(status, repo_path)| {
        status != RepoStatus::Missing && same_checkout(repo_path, path)
    })
}

/// Copy status and path from a fresh `list_repos` result onto the open catalog.
/// Rows the listing no longer contains are left as they are.
pub(crate) fn apply_listed_repos(
    repos: &mut [gitwave_core::domain::workspace::RepoRef],
    listed: &[gitwave_core::domain::workspace::RepoRef],
) {
    for repo in repos.iter_mut() {
        if let Some(next) = listed.iter().find(|item| item.id == repo.id) {
            repo.status = next.status;
            repo.path = next.path.clone();
        }
    }
}

fn checkout_key(path: &str) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| std::path::PathBuf::from(path));
    let text = resolved.to_string_lossy().into_owned();
    #[cfg(windows)]
    let text = text.to_lowercase();
    text
}

pub struct Panel {
    target: Repository,
    workbench: WeakEntity<crate::Workbench>,
    owner: WeakEntity<crate::repository::RepoView>,
    entries: Vec<WorktreeInfo>,
    section: SectionState,
    loaded: bool,
    load_error: Option<String>,
    action_error: Option<String>,
    busy: bool,
    generation: u64,
    active: bool,
}

impl Panel {
    pub fn new(
        target: Repository,
        workbench: WeakEntity<crate::Workbench>,
        owner: WeakEntity<crate::repository::RepoView>,
    ) -> Self {
        Self {
            target,
            workbench,
            owner,
            entries: Vec::new(),
            section: SectionState::new(),
            loaded: false,
            load_error: None,
            action_error: None,
            busy: false,
            generation: 0,
            active: false,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.generation += 1;
        self.busy = false;
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            list_worktrees_in_repo(&target.core, &target.workspace, &target.repo)
                .map_err(|error| locale::app_error(&error))
        });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            _ = panel.update(cx, |panel, cx| {
                if panel.generation != generation {
                    return;
                }
                match result {
                    Ok(entries) => {
                        panel.section.observe(entries.len());
                        panel.entries = entries;
                        panel.loaded = true;
                        panel.load_error = None;
                    }
                    Err(error) => panel.load_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn switch(&mut self, path: String, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let workbench = self.workbench.clone();
        let workspace = self.target.workspace.clone();
        let panel = cx.entity().downgrade();
        cx.defer(move |cx| {
            let opened = workbench.upgrade().is_some_and(|workbench| {
                workbench.update(cx, |workbench, cx| {
                    workbench.activate_checkout(&workspace, &path, cx)
                })
            });
            if opened {
                return;
            }
            _ = panel.update(cx, |panel, cx| {
                if panel.busy {
                    return;
                }
                panel.busy = true;
                panel.action_error = None;
                cx.notify();
                let core = panel.target.core.clone();
                let task = cx.background_executor().spawn(async move {
                    add_local_repo(&core, workspace, path)
                        .map_err(|error| locale::app_error(&error))
                });
                cx.spawn(async move |panel, cx| {
                    let result = task.await;
                    _ = panel.update(cx, |panel, cx| {
                        panel.busy = false;
                        match result {
                            Ok(repo) => {
                                let workspace = panel.target.workspace.clone();
                                let workbench = panel.workbench.clone();
                                cx.defer(move |cx| {
                                    if let Some(workbench) = workbench.upgrade() {
                                        workbench.update(cx, |workbench, cx| {
                                            workbench.repositories_added(
                                                &workspace,
                                                vec![repo],
                                                true,
                                                cx,
                                            );
                                        });
                                    }
                                });
                            }
                            Err(error) => {
                                panel.action_error = Some(error);
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            });
        });
    }

    fn remove(&mut self, name: String, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.action_error = None;
        cx.notify();
        let target = self.target.clone();
        let owner = self.owner.clone();
        let workbench = self.workbench.clone();
        let task = cx.background_executor().spawn(async move {
            remove_worktree_in_repo(&target.core, &target.workspace, &target.repo, name)
                .map_err(|error| locale::app_error(&error))
        });
        let workspace = self.target.workspace.clone();
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            let again = panel.clone();
            _ = panel.update(cx, |panel, cx| {
                panel.busy = false;
                match result {
                    Ok(()) => {
                        let owner = owner.clone();
                        let workbench = workbench.clone();
                        let workspace = workspace.clone();
                        cx.defer(move |cx| {
                            if let Some(owner) = owner.upgrade() {
                                owner.update(cx, |view, cx| view.refresh_branches(cx));
                            }
                            if let Some(workbench) = workbench.upgrade() {
                                workbench.update(cx, |view, cx| {
                                    view.refresh_repo_presence(&workspace, cx);
                                });
                            }
                            _ = again.update(cx, |panel, cx| panel.refresh(cx));
                        });
                    }
                    Err(error) => {
                        panel.action_error = Some(error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.entries.len();
        let expanded = self.section.expanded();
        let header = if count == 0 {
            crate::empty::section_title(locale::worktrees("title")).into_any_element()
        } else {
            crate::empty::disclosure(
                locale::worktrees("title"),
                expanded,
                None,
                cx.listener(|panel, _, _, cx| {
                    panel.section.toggle();
                    cx.notify();
                }),
            )
            .into_any_element()
        };
        let shown = self.action_error.clone().or(self.load_error.clone());
        div()
            .flex()
            .flex_col()
            .child(header)
            .when_some(shown, |section, error| {
                section.child(
                    div()
                        .id("worktree-list-error")
                        .px_3()
                        .text_size(px(12.))
                        .text_color(rgb(0xc23d43))
                        .child(error.clone())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|panel, _, _, cx| {
                                panel.action_error = None;
                                cx.notify();
                            }),
                        ),
                )
            })
            .when(count == 0 && self.loaded, |section| {
                section.child(
                    div()
                        .px_3()
                        .py_1()
                        .text_size(px(12.))
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(locale::worktrees("empty")),
                )
            })
            .when(count > 0 && expanded, |section| {
                section.children(
                    self.entries
                        .iter()
                        .enumerate()
                        .map(|(index, entry)| row(index, entry, self.busy, cx)),
                )
            })
    }
}

/// One label so `.truncate()` can ellipsize the whole line. The branch
/// suffix is a highlight, not a second flex child.
fn title_label(name: &str, branch: Option<&str>) -> (String, Option<std::ops::Range<usize>>) {
    let Some(branch) = branch.filter(|branch| !branch.is_empty()) else {
        return (name.to_owned(), None);
    };
    let mut label = String::with_capacity(name.len() + branch.len() + 3);
    label.push_str(name);
    let start = label.len();
    label.push_str(" · ");
    label.push_str(branch);
    let end = label.len();
    (label, Some(start..end))
}

fn row(index: usize, entry: &WorktreeInfo, busy: bool, cx: &mut Context<Panel>) -> Div {
    let name = entry.name.clone();
    let path = entry.path.clone();
    let branch = entry.branch.clone();
    let actions = linked_actions(entry.is_main);
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .child(icon("folder-tree", 14.))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child({
                    let (label, branch_span) = title_label(name.as_str(), branch.as_deref());
                    let text = StyledText::new(label).with_highlights(
                        branch_span.filter(|span| !span.is_empty()).map(|span| {
                            (
                                span,
                                HighlightStyle {
                                    color: Some(rgb(crate::palette::text_muted()).into()),
                                    font_weight: Some(FontWeight::NORMAL),
                                    ..Default::default()
                                },
                            )
                        }),
                    );
                    div().min_w_0().truncate().text_size(px(13.)).child(text)
                })
                .child(
                    div()
                        .truncate()
                        .text_size(px(10.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(path.clone()),
                ),
        )
        .when(actions, |row| {
            let switch_path = path.clone();
            let remove_name = name;
            row.child(
                Button::new(("worktree-switch", index))
                    .accessibility_label(locale::worktrees("switchTitle"))
                    .tooltip(|window, cx| {
                        Tooltip::new(locale::worktrees("switchTitle")).build(window, cx)
                    })
                    .disabled(busy)
                    .w(px(24.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("arrow-right-left", 12.))
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.switch(switch_path.clone(), cx);
                    })),
            )
            .child(
                Button::new(("worktree-remove", index))
                    .accessibility_label(locale::worktrees("removeTitle"))
                    .tooltip(|window, cx| {
                        Tooltip::new(locale::worktrees("removeTitle")).build(window, cx)
                    })
                    .disabled(busy)
                    .w(px(24.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xc23d43))
                    .child(icon("trash", 12.))
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.remove(remove_name.clone(), cx);
                    })),
            )
        })
        .when(!actions, |row| {
            row.child(
                div()
                    .text_size(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(crate::palette::accent()))
                    .child(locale::worktrees("main")),
            )
        })
}

#[cfg(test)]
#[path = "worktree_panel_tests.rs"]
mod tests;
