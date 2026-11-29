use crate::files::Directory;
use crate::graph::{self, RowArt};
use gitwave_core::application::{
    AppContext as Core, get_commit_details,
    use_cases::{DiffPreviewRequest, get_commit_page, get_diff_preview},
};
use gitwave_core::domain::history::{CommitDetails, CommitSummary};

use crate::diff::Patch;
use gpui_kit::{prelude::*, *};
use std::{collections::HashSet, sync::Arc};

fn icon(name: &str, size: f32) -> impl IntoElement + use<> {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .text_color(rgb(0x55555b))
}

const PAGE: u32 = 300;

#[derive(Clone)]
pub struct Repository {
    pub core: Core,
    pub workspace: String,
    pub repo: String,
}

pub struct History {
    target: Repository,
    commits: Vec<CommitSummary>,
    art: Vec<RowArt>,
    graph_width: f32,
    cursor: Option<String>,
    has_more: bool,
    paging: bool,
    page_error: Option<String>,
    selected: Option<String>,
    details: Option<CommitDetails>,
    detail_error: Option<String>,
    file: Option<String>,
    tree: Directory,
    expanded: HashSet<String>,
    head: Option<String>,
    preview: Option<Arc<Patch>>,
    split: bool,
    commit_request: u64,
    file_request: u64,
    capped_at: Option<u32>,
    preview_error: Option<String>,
    scroll: UniformListScrollHandle,
}

impl History {
    pub fn new(target: Repository, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            target,
            commits: vec![],
            art: vec![],
            graph_width: 16.,
            cursor: None,
            has_more: true,
            paging: false,
            page_error: None,
            selected: None,
            details: None,
            detail_error: None,
            file: None,
            tree: Directory::default(),
            expanded: HashSet::new(),
            head: None,
            preview: None,
            split: false,
            commit_request: 0,
            file_request: 0,
            capped_at: None,
            preview_error: None,
            scroll: UniformListScrollHandle::new(),
        };
        view.page(cx);
        view
    }

    fn page(&mut self, cx: &mut Context<Self>) {
        if self.paging || !self.has_more {
            return;
        }
        self.paging = true;
        self.page_error = None;
        let target = self.target.clone();
        let cursor = self.cursor.clone();
        let task = cx.background_executor().spawn(async move {
            let path = gitwave_core::application::use_cases::selected_repo_path(
                &target.core,
                &target.workspace,
                &target.repo,
            )?;
            let repo = target.core.open_repo(&path)?;
            let head = repo
                .head()
                .ok()
                .and_then(|r| r.target())
                .map(|oid| oid.to_string());
            let fetch = |cursor| {
                get_commit_page(
                    &target.core,
                    &target.workspace,
                    &target.repo,
                    PAGE,
                    None,
                    cursor,
                )
            };
            let (page, replace) = match fetch(cursor.as_deref()) {
                Err(error)
                    if cursor.is_some()
                        && error.code()
                            == gitwave_core::domain::error_codes::git::HISTORY_CURSOR_EXPIRED =>
                {
                    (fetch(None)?, true)
                }
                page => (page?, cursor.is_none()),
            };
            Ok::<_, gitwave_core::domain::error::AppError>((head, page, replace))
        });
        cx.spawn(async move |this, cx| {
            let page = task.await;
            _ = this.update(cx, |view, cx| {
                view.paging = false;
                match page {
                    Ok((head, page, replace)) => {
                        view.head = head;
                        view.cursor = page.next_cursor;
                        view.has_more = page.has_more;
                        if replace {
                            view.commits.clear();
                        }
                        view.capped_at = page.snapshot_truncated.then_some(page.snapshot_size);
                        view.commits.extend(page.commits);
                        let lane = view.commits.iter().map(|c| c.lane).max().unwrap_or(0);
                        view.graph_width = graph::lane_x(lane) + 8.;
                        view.art = graph::route(&view.commits);
                    }
                    Err(error) => view.page_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, sha: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&sha) && self.detail_error.is_none() {
            return;
        }
        self.commit_request += 1;
        self.file_request += 1;
        let request_id = self.commit_request;
        self.selected = Some(sha.clone());
        self.details = None;
        self.detail_error = None;
        self.file = None;
        self.preview = None;
        self.preview_error = None;
        let target = self.target.clone();
        let requested = sha.clone();
        let task = cx.background_executor().spawn(async move {
            get_commit_details(
                &target.core,
                &target.workspace,
                Some(&target.repo),
                &requested,
            )
        });
        cx.spawn(async move |this, cx| {
            let details = task.await;
            _ = this.update(cx, |view, cx| {
                if view.commit_request != request_id {
                    return;
                }
                match details {
                    Ok(details) => {
                        view.tree = Directory::build(details.files.iter().map(|f| f.path.as_str()));
                        view.expanded.clear();
                        let first = view
                            .tree
                            .all()
                            .into_iter()
                            .find(|e| !e.directory)
                            .map(|e| e.path);
                        if let Some(first) = &first {
                            view.expanded.extend(
                                first.match_indices('/').map(|(i, _)| first[..i].to_owned()),
                            );
                        }
                        view.details = Some(details);
                        if let Some(path) = first {
                            view.select_file(path, cx);
                        }
                    }
                    Err(error) => view.detail_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_file(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(sha) = self.selected.clone() else {
            return;
        };
        self.file_request += 1;
        let request_id = self.file_request;
        self.file = Some(path.clone());
        self.preview = None;
        self.preview_error = None;
        let request = DiffPreviewRequest {
            compare: None,
            path: Some(path.clone()),
            staged: None,
            commit_oid: Some(sha.clone()),
            stash_oid: None,
            expanded: false,
        };
        let target = self.target.clone();
        let task = cx.background_executor().spawn(async move {
            get_diff_preview(&target.core, &target.workspace, &target.repo, &request)
                .map(|p| Arc::new(Patch::from(p)))
        });
        cx.spawn(async move |this, cx| {
            let preview = task.await;
            _ = this.update(cx, |view, cx| {
                if view.file_request != request_id {
                    return;
                }
                match preview {
                    Ok(preview) => view.preview = Some(preview),
                    Err(error) => view.preview_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn history_row(&self, i: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let commit = &self.commits[i];
        let sha = commit.sha.clone();
        let selected = self.selected.as_ref() == Some(&sha);
        // The checkout can be detached or point away from the newest visible row.
        div()
            .id(("commit", i))
            .w_full()
            .h(px(graph::HEIGHT))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .border_l_2()
            .border_color(if selected {
                rgb(0x007aff).into()
            } else {
                transparent_black()
            })
            .when(selected, |row| row.bg(rgb(0xe0ecf9)))
            .hover(|row| row.bg(rgb(0xf4f4f5)))
            .child(graph::cell(
                commit,
                self.art[i].clone(),
                self.graph_width,
                self.head.as_ref() == Some(&sha),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(commit.message_summary.clone()),
            )
            .child(
                div().w(relative(0.2)).truncate().child(
                    commit
                        .refs
                        .iter()
                        .map(|r| r.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
            )
            .child(
                div()
                    .w(px(64.))
                    .text_size(px(11.))
                    .child(sha.chars().take(7).collect::<String>()),
            )
            .child(
                div()
                    .w(px(112.))
                    .truncate()
                    .text_size(px(11.))
                    .child(commit.author.clone()),
            )
            .on_click(cx.listener(move |view, _, _, cx| view.select(sha.clone(), cx)))
    }

    fn inspector(&self, cx: &Context<Self>) -> AnyElement {
        if let Some(error) = &self.detail_error {
            return div().p_3().child(error.clone()).into_any_element();
        }
        let Some(details) = &self.details else {
            let (title, description) = if self.selected.is_some() {
                ("Loading…", "")
            } else {
                (
                    "No commit selected",
                    "Click a commit in the history graph to see its diff.",
                )
            };
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(div().text_color(rgb(0x55555b)).child(description))
                .into_any_element();
        };
        let files = self
            .tree
            .rows(&self.expanded)
            .into_iter()
            .enumerate()
            .map(|(i, entry)| {
                let path = entry.path;
                let folder = entry.directory;
                let row = div()
                    .id(("file", i))
                    .h(px(28.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(8. + 12. * entry.depth as f32))
                    .pr_2()
                    .border_l(px(3.))
                    .border_color(transparent_black())
                    .hover(|d| d.bg(rgb(0xdfdfdf)))
                    .when(self.file.as_ref() == Some(&path), |d| {
                        d.bg(rgb(0xdcebf7)).border_color(rgb(0x0088ff))
                    })
                    .when(folder, |d| {
                        d.child(icon(
                            if self.expanded.contains(&path) {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            12.,
                        ))
                    })
                    .child(
                        div()
                            .when(!folder, |d| d.ml(px(18.)))
                            .child(icon(if folder { "folder" } else { "file" }, 14.)),
                    )
                    .child(
                        div()
                            .truncate()
                            .when(!folder, |d| d.font_family("monospace"))
                            .child(entry.name.to_owned()),
                    );
                row.on_click(cx.listener(move |view, _, _, cx| {
                    if folder {
                        if !view.expanded.remove(&path) {
                            view.expanded.insert(path.clone());
                        }
                        cx.notify();
                    } else {
                        view.select_file(path.clone(), cx);
                    }
                }))
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .child(details.message_full.trim().to_owned()),
            )
            .child(
                div()
                    .flex()
                    .min_h_0()
                    .flex_1()
                    .child(
                        div()
                            .id("files")
                            .overflow_y_scroll()
                            .w(relative(0.24))
                            .children(files),
                    )
                    .child(div().flex_1().min_w_0().child(self.diff(cx))),
            )
            .into_any_element()
    }

    fn diff(&self, cx: &Context<Self>) -> AnyElement {
        if let Some(error) = &self.preview_error {
            return div().p_2().child(error.clone()).into_any_element();
        }
        let Some(preview) = &self.preview else {
            return div()
                .p_2()
                .child(if self.file.is_some() {
                    "Loading…"
                } else {
                    "No file changes in this commit"
                })
                .into_any_element();
        };
        let toolbar = div()
            .h(px(40.))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(0xdbdbdd))
            .bg(rgb(0xf4f4f5))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(self.file.clone().unwrap_or_default()),
            )
            .child(
                div()
                    .text_color(rgb(0x16924b))
                    .child(format!("+{}", preview.additions)),
            )
            .child(
                div()
                    .text_color(rgb(0xd22f48))
                    .child(format!("-{}", preview.deletions)),
            )
            .child(
                div()
                    .id("diff-mode")
                    .role(Role::Button)
                    .aria_label(if self.split {
                        "Unified view"
                    } else {
                        "Split view"
                    })
                    .p_1()
                    .child(icon(if self.split { "square" } else { "columns-2" }, 14.))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.split = !view.split;
                        cx.notify();
                    })),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .when(preview.too_large, |d| d.child("File too large to preview"))
            .when(preview.truncated, |d| d.child("Diff truncated"))
            .child(div().flex_1().min_h_0().child(preview.render(self.split)))
            .into_any_element()
    }
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h(relative(0.42))
                    .min_h_0()
                    .child(
                        uniform_list(
                            "history",
                            self.commits.len(),
                            cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                                if range.end.saturating_add(43) >= view.commits.len()
                                    && view.page_error.is_none()
                                {
                                    view.page(cx);
                                }
                                range.map(|i| view.history_row(i, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .flex_1(),
                    )
                    .when_some(self.capped_at.filter(|_| !self.has_more), |d, n| {
                        d.child(format!("Showing the first {n} commits"))
                    })
                    .when_some(self.page_error.as_ref(), |d, error| {
                        d.child(
                            div()
                                .id("retry-history")
                                .child(format!("{error} · Retry"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.page(cx);
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(div().h(px(5.)).bg(rgb(0xdbdbdd)))
            .child(div().min_h_0().flex_1().child(self.inspector(cx)))
    }
}
