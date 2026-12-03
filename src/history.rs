use crate::files::Directory;
use crate::graph::{self, RowArt};
use crate::repository::RepoView;
use crate::split::{self, Divider, Layout};
use gitwave_core::application::{
    AppContext as Core, get_commit_details,
    use_cases::{DiffPreviewRequest, get_commit_page},
};
use gitwave_core::domain::history::{CommitDetails, CommitPage, CommitSummary};

use crate::diff::{LoadedPatch, Patch};
use gpui_kit::{base::ElementExt, prelude::*, *};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

pub(crate) mod commit_rewrite_dialog;
mod menu;
pub(crate) mod ref_delete;
pub(crate) mod reset_dialog;
use menu::CommitMenu;

pub fn icon(name: &str, size: f32) -> impl IntoElement + use<> {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .text_color(rgb(crate::palette::text_secondary()))
}

/// File-tree marks inherit the row color on the web. The shared helper
/// always paints secondary, so these set primary themselves.
fn tree_icon(name: &str, size: f32) -> impl IntoElement + use<> {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(rgb(crate::palette::text_primary()))
}

// HTML uses the document's LTR paragraph direction even when a subject begins
// with Arabic or Hebrew. GPUI derives that direction from the first strong
// character. The mark is only for shaping the visible, single-line label.
fn row_text(value: &str) -> String {
    if unicode_bidi::get_base_direction(value) == unicode_bidi::Direction::Rtl {
        format!("\u{200e}{value}")
    } else {
        value.to_owned()
    }
}

const PAGE: u32 = 300;

#[derive(Clone)]
pub struct Repository {
    pub core: Core,
    pub workspace: String,
    pub repo: String,
}

impl Repository {
    pub fn commit_page(
        &self,
        limit: u32,
        filter: Option<&str>,
        cursor: Option<&str>,
    ) -> gitwave_core::domain::error::Result<(CommitPage, bool)> {
        let fetch = |cursor| {
            get_commit_page(
                &self.core,
                &self.workspace,
                &self.repo,
                limit,
                filter,
                cursor,
            )
        };
        match fetch(cursor) {
            Err(error)
                if cursor.is_some()
                    && error.code()
                        == gitwave_core::domain::error_codes::git::HISTORY_CURSOR_EXPIRED =>
            {
                Ok((fetch(None)?, true))
            }
            page => Ok((page?, cursor.is_none())),
        }
    }
}

pub struct History {
    target: Repository,
    owner: WeakEntity<RepoView>,
    layout: Entity<Layout>,
    commits: Vec<CommitSummary>,
    art: Vec<RowArt>,
    refs: HashMap<String, Rc<crate::refs::GraphRefs>>,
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
    branch: Option<String>,
    message_expanded: bool,
    pub comparison_base: Option<String>,
    pending_locate: Option<String>,
    preview: Option<Arc<Patch>>,
    file_task: Option<Task<()>>,
    show_images: bool,
    split: bool,
    commit_request: u64,
    page_request: u64,
    file_request: u64,
    capped_at: Option<u32>,
    preview_error: Option<String>,
    blame: Option<crate::blame::Session>,
    scroll: UniformListScrollHandle,
    list_focus: FocusHandle,
    more_focus: FocusHandle,
    commit_menu: Option<CommitMenu>,
}

// The release footer has two 8px insets and a 12.5px line box.
// UniformList reserves one 28px item; account for the remaining device pixels.
fn footer_extra(window: &Window) -> Pixels {
    let scale = window.scale_factor();
    px((28.5 * scale).ceil() / scale - graph::HEIGHT)
}

impl History {
    pub fn new(
        target: Repository,
        layout: Entity<Layout>,
        owner: WeakEntity<RepoView>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&layout, |_, _, cx| cx.notify()).detach();
        let mut view = Self {
            target,
            owner,
            layout,
            commits: vec![],
            art: vec![],
            refs: HashMap::new(),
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
            branch: None,
            message_expanded: false,
            comparison_base: None,
            pending_locate: None,
            preview: None,
            file_task: None,
            show_images: false,
            split: false,
            commit_request: 0,
            page_request: 0,
            file_request: 0,
            capped_at: None,
            preview_error: None,
            blame: None,
            scroll: UniformListScrollHandle::new(),
            list_focus: cx.focus_handle(),
            more_focus: cx.focus_handle(),
            commit_menu: None,
        };
        view.page(cx);
        view
    }

    pub fn update_head(
        &mut self,
        status: &gitwave_core::domain::working_copy::WorkingCopy,
        cx: &mut Context<Self>,
    ) {
        let head = (!status.sha.is_empty()).then_some(status.sha.as_str());
        let branch =
            head.and_then(|_| (status.branch != "(detached)").then_some(status.branch.as_str()));
        if self.head.as_deref() != head || self.branch.as_deref() != branch {
            self.head = head.map(str::to_owned);
            self.branch = branch.map(str::to_owned);
            cx.notify();
        }
    }

    pub fn reset_inspector(&mut self, cx: &mut Context<Self>) {
        self.clear_commit_menu(cx);
        self.message_expanded = false;
        self.comparison_base = None;
        self.pending_locate = None;
        self.expanded.clear();
        if let Some(path) = &self.file {
            self.expanded
                .extend(path.match_indices('/').map(|(i, _)| path[..i].to_owned()));
        }
        cx.notify();
    }

    pub fn show_image_previews(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.show_images == visible {
            return;
        }
        self.show_images = visible;
        if let Some(path) = self
            .file
            .clone()
            .filter(|path| crate::image_diff::is_image_path(path))
        {
            // A hidden inspector keeps the selection, and releases the decoded image.
            self.select_file(path, cx);
        }
    }

    pub(crate) fn selected_sha(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn locate(&mut self, sha: String, cx: &mut Context<Self>) {
        self.layout.update(cx, |l, cx| {
            l.focused = false;
            cx.notify();
        });
        self.select(sha.clone(), cx);
        self.pending_locate = Some(sha);
        self.resume_locate(cx);
    }
    fn resume_locate(&mut self, cx: &mut Context<Self>) {
        let Some(sha) = &self.pending_locate else {
            return;
        };
        if let Some(i) = self.commits.iter().position(|c| &c.sha == sha) {
            self.scroll.scroll_to_item_strict(i, ScrollStrategy::Center);
            self.pending_locate = None;
        } else if self.has_more && self.page_error.is_none() {
            self.page(cx);
        } else if !self.has_more {
            self.pending_locate = None;
        }
        cx.notify();
    }
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.commits.clear();
        self.art.clear();
        self.refs.clear();
        self.refresh(cx);
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.clear_commit_menu(cx);
        self.paging = false;
        self.has_more = true;
        self.cursor = None;
        self.capped_at = None;
        self.page(cx);
    }

    fn page(&mut self, cx: &mut Context<Self>) {
        if self.paging || !self.has_more {
            return;
        }
        self.paging = true;
        self.page_request += 1;
        let request = self.page_request;
        self.page_error = None;
        cx.notify();
        let target = self.target.clone();
        let cursor = self.cursor.clone();
        let task = cx
            .background_executor()
            .spawn(async move { target.commit_page(PAGE, None, cursor.as_deref()) });
        cx.spawn(async move |this, cx| {
            let page = task.await;
            _ = this.update(cx, |view, cx| {
                if view.page_request != request {
                    return;
                }
                view.paging = false;
                match page {
                    Ok((page, replace)) => {
                        view.cursor = page.next_cursor;
                        view.has_more = page.has_more;
                        if replace {
                            view.commits.clear();
                            view.refs.clear();
                        }
                        view.capped_at = page.snapshot_truncated.then_some(page.snapshot_size);
                        for commit in &page.commits {
                            if !commit.refs.is_empty() {
                                view.refs.insert(
                                    commit.sha.clone(),
                                    Rc::new(crate::refs::GraphRefs::new(&commit.refs)),
                                );
                            }
                        }
                        view.commits.extend(page.commits);
                        let lane = view.commits.iter().map(|c| c.lane).max().unwrap_or(0);
                        view.graph_width = graph::lane_x(lane) + 8.;
                        view.art = graph::route(&view.commits);
                        view.resume_locate(cx);
                    }
                    Err(error) => view.page_error = Some(crate::locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, sha: String, cx: &mut Context<Self>) {
        self.pending_locate = None;
        if self.selected.as_ref() == Some(&sha) && self.detail_error.is_none() {
            return;
        }
        self.clear_commit_menu(cx);
        self.commit_request += 1;
        self.file_request += 1;
        self.file_task = None;
        let request_id = self.commit_request;
        self.selected = Some(sha.clone());
        self.details = None;
        self.detail_error = None;
        self.file = None;
        self.blame = None;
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
        self.blame = None;
        self.preview = None;
        self.preview_error = None;
        self.file_task = None;
        cx.notify();
        if !self.show_images && crate::image_diff::is_image_path(&path) {
            return;
        }
        let request = DiffPreviewRequest {
            compare: None,
            path: Some(path),
            staged: None,
            commit_oid: Some(sha),
            stash_oid: None,
            expanded: false,
        };
        let target = self.target.clone();
        let task = cx
            .background_executor()
            .spawn(async move { LoadedPatch::load(&target, &request, None).await });
        self.file_task = Some(cx.spawn(async move |this, cx| {
            let preview = task.await;
            _ = this.update(cx, |view, cx| {
                if view.file_request != request_id {
                    return;
                }
                match preview {
                    Ok(preview) => view.preview = Some(preview.mount(None, cx)),
                    Err(error) => view.preview_error = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn scroll_page(
        &self,
        event: &KeyDownEvent,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.modifiers.control
            || key.modifiers.alt
            || key.modifiers.platform
            || (key.modifiers.shift && key.key != "space")
        {
            return;
        }
        let state = self.scroll.0.borrow();
        let Some(size) = state.last_item_size else {
            return;
        };
        let max = (size.contents.height - size.item.height).max(px(0.));
        let height = size.item.height
            + if max > px(0.) && (self.paging || !self.has_more) {
                footer_extra(window)
            } else {
                px(0.)
            };
        let page = (height * 0.8).floor();
        let line = if cfg!(target_os = "linux") {
            px(f32::from(height).powf(2. / 3.).floor())
        } else {
            px(40.)
        };
        let mut offset = state.base_handle.offset();
        let current = -offset.y;
        let top = match key.key.as_str() {
            "space" if key.modifiers.shift => current - page,
            "space" | "pagedown" => current + page,
            "pageup" => current - page,
            "down" => current + line,
            "up" => current - line,
            "home" => px(0.),
            "end" => max,
            _ => return,
        }
        .clamp(px(0.), max);
        offset.y = -top;
        state.base_handle.set_offset(offset);
        // Virtualization can unmount the focused row. Keep subsequent page keys in the list.
        if row.is_some_and(|i| {
            let row_top = px(i as f32 * graph::HEIGHT);
            row_top + px(graph::HEIGHT) <= top || row_top >= top + height
        }) {
            self.list_focus.focus(window, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn history_row(
        &self,
        i: usize,
        width: Pixels,
        rem: Pixels,
        now: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let commit = &self.commits[i];
        let sha = commit.sha.clone();
        let selected = self.selected.as_ref() == Some(&sha);
        let show_tooltips = self.commit_menu.is_none();
        let head = self.head.as_ref() == Some(&sha);
        let short_sha = sha.chars().take(7).collect::<String>();
        let label = format!("{short_sha} {} {}", commit.message_summary, commit.author);
        let enter_sha = sha.clone();
        let secondary_sha = sha.clone();
        let keyboard_sha = sha.clone();
        let source = window
            .use_keyed_state(
                SharedString::from(format!("row-focus/{sha}")),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let secondary_source = source.clone();
        let origin = Rc::new(Cell::new(Point::default()));
        let keyboard_origin = origin.clone();
        div()
            .id(SharedString::from(format!("commit/{sha}")))
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(if selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .when(head, |row| row.aria_description("HEAD"))
            .track_focus(&source)
            .tab_stop(true)
            .cursor_pointer()
            .w(width.max(px(self.graph_width + 420.)))
            .h(px(graph::HEIGHT))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .border_l(px(3.))
            .border_color(if selected || head {
                rgb(crate::palette::accent()).into()
            } else {
                transparent_black()
            })
            .when(selected, |row| {
                row.bg(rgb(crate::palette::history_selection()))
            })
            .when(!selected, |row| {
                row.hover(|d| d.bg(rgb(crate::palette::elevated())))
            })
            .child(graph::cell(
                commit,
                self.art[i].clone(),
                self.graph_width,
                head,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("commit-subject")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(head || selected, |d| d.font_weight(FontWeight::MEDIUM))
                            .when(show_tooltips, |label| {
                                label.tooltip({
                                    let subject = commit.message_summary.clone();
                                    move |w, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(subject.clone())
                                            .build(w, cx)
                                    }
                                })
                            })
                            .child(row_text(&commit.message_summary)),
                    )
                    .child(crate::refs::column(
                        self.refs.get(&sha),
                        head,
                        &self.ref_context(sha.clone(), source.clone(), cx),
                    ))
                    .when(width >= rem * 32., |row| {
                        row.child(
                            div()
                                .w(rems(crate::fonts::mono_px(4.)))
                                .flex_none()
                                .whitespace_nowrap()
                                .font(crate::fonts::mono())
                                .text_size(px(crate::fonts::mono_px(11.)))
                                .text_color(rgb(crate::palette::text_muted()))
                                .child(short_sha),
                        )
                    })
                    .when(width >= rem * 42., |row| {
                        let author = commit.author.clone();
                        let date = crate::history_time::label(
                            commit.time,
                            now,
                            crate::commit_header::chinese_ui(),
                        );
                        row.child(
                            div()
                                .id("commit-author-col")
                                .w(rems(7.))
                                .flex_none()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(crate::palette::text_muted()))
                                .when(show_tooltips, |label| {
                                    label.tooltip({
                                        let author = author.clone();
                                        move |w, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                author.clone(),
                                            )
                                            .build(w, cx)
                                        }
                                    })
                                })
                                .child(row_text(&author)),
                        )
                        .child(
                            div()
                                .id("commit-date-col")
                                .font_features(crate::fonts::tabular_digits())
                                .w(rems(4.))
                                .flex_none()
                                .truncate()
                                .text_right()
                                .text_size(px(11.))
                                .text_color(rgb(crate::palette::text_muted()))
                                .when(show_tooltips, |label| {
                                    label.tooltip({
                                        let date = date.clone();
                                        move |w, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(date.clone())
                                                .build(w, cx)
                                        }
                                    })
                                })
                                .child(date),
                        )
                    }),
            )
            .on_prepaint(move |bounds, _, _| {
                origin.set(point(bounds.left() + px(12.), bounds.bottom() - px(1.)));
            })
            .on_aux_click(cx.listener(move |view, e: &ClickEvent, window, cx| {
                if e.is_secondary() {
                    view.open_row_menu(
                        secondary_sha.clone(),
                        secondary_source.clone(),
                        e.position(),
                        window,
                        cx,
                    );
                }
            }))
            .on_key_down(cx.listener(move |view, e: &KeyDownEvent, window, cx| {
                let key = e.keystroke.key.as_str();
                if ((key == "f10" && e.keystroke.modifiers.shift)
                    || matches!(key, "menu" | "context-menu"))
                    && source.is_focused(window)
                {
                    view.open_row_menu(
                        keyboard_sha.clone(),
                        source.clone(),
                        keyboard_origin.get(),
                        window,
                        cx,
                    );
                } else if key == "enter" {
                    view.select(enter_sha.clone(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                } else {
                    view.scroll_page(e, Some(i), window, cx);
                }
            }))
            .on_click(cx.listener(move |view, e: &ClickEvent, _, cx| {
                if let ClickEvent::Keyboard(key) = e
                    && matches!(key.button, KeyboardButton::Space)
                {
                    return;
                }
                view.select(sha.clone(), cx);
            }))
    }

    fn commit_list(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("history-keyboard-scroll")
            .role(Role::Region)
            .aria_label(crate::locale::graph("title"))
            .track_focus(&self.list_focus)
            .tab_stop(true)
            .on_key_down(cx.listener(|view, e: &KeyDownEvent, w, cx| {
                if view.list_focus.is_focused(w) {
                    view.scroll_page(e, None, w, cx);
                }
            }))
            .flex_1()
            .min_h_0()
            .child(
                container_query(cx.processor(|view, size: Size<Pixels>, w, cx| {
                    let width = size.width;
                    let rem = w.rem_size();
                    let count = view.commits.len();
                    let has_footer = view.paging || !view.has_more;
                    let footer_height = px(graph::HEIGHT) + footer_extra(w);
                    let overflows = px(count as f32 * graph::HEIGHT) + footer_height > size.height;
                    let height = if has_footer && overflows {
                        (size.height - footer_extra(w)).max(px(0.))
                    } else {
                        size.height
                    };
                    let list = uniform_list(
                        "history",
                        count + usize::from(has_footer),
                        cx.processor(move |view, range: std::ops::Range<usize>, window, cx| {
                            if range.end.saturating_add(43) >= count && view.page_error.is_none() {
                                view.page(cx);
                            }
                            let now = chrono::Utc::now().timestamp();
                            range
                                .map(|i| {
                                    if i < count {
                                        view.history_row(i, width, rem, now, window, cx)
                                            .into_any_element()
                                    } else {
                                        view.history_footer(width, footer_height).into_any_element()
                                    }
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                    .track_scroll(&view.scroll)
                    .size_full();
                    div().relative().w_full().h(height).child(list).child(
                        crate::ui::vertical_scrollbar(
                            cx,
                            "history-commits-scrollbar",
                            &view.scroll,
                        ),
                    )
                }))
                .size_full(),
            )
    }

    fn history_footer(&self, width: Pixels, height: Pixels) -> impl IntoElement + use<> {
        let text = if self.paging {
            crate::locale::graph("loadingOlder").to_owned()
        } else {
            let key = if self.capped_at.is_some() {
                "endOfSnapshot"
            } else {
                "endOfHistory"
            };
            crate::locale::graph_count(key, self.commits.len())
        };
        div()
            .id("history-footer")
            .role(Role::Paragraph)
            .aria_label(text.clone())
            .w(width)
            .h(height)
            .pt_2()
            .text_center()
            .text_size(px(10.))
            .line_height(px(12.5))
            .text_color(rgb(crate::palette::text_muted()))
            .child(text)
    }

    fn inspector(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = &self.detail_error {
            return div().p_3().child(error.clone()).into_any_element();
        }
        let Some(details) = &self.details else {
            let (title, description) = if self.selected.is_some() {
                (crate::locale::loading(), "")
            } else {
                (
                    crate::locale::empty_state("noCommitTitle"),
                    crate::locale::empty_state("noCommitDescription"),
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
                .child(
                    div()
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(description),
                )
                .into_any_element();
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(crate::revisions::toolbar(
                &self.target,
                &details.sha,
                self.file.as_deref(),
                self.comparison_base.as_deref(),
                cx,
            ))
            .child(crate::commit_header::header(
                details,
                self.commits
                    .iter()
                    .find(|c| c.sha == details.sha)
                    .map_or(&[], |c| c.refs.as_slice()),
                self.branch.as_deref(),
                self.message_expanded,
                {
                    let sha = details.sha.clone();
                    let target = self.target.clone();
                    let subject = details
                        .message_full
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    let explain_sha = sha.clone();
                    let explain_target = target.clone();
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap_1()
                        .child(crate::ui::button(
                            cx,
                            crate::locale::ai_preview("open"),
                            true,
                            move |_, window, cx| {
                                crate::commit_explain::open(
                                    target.clone(),
                                    sha.clone(),
                                    window,
                                    cx,
                                );
                            },
                        ))
                        .child(crate::ui::button(
                            cx,
                            crate::locale::commit_message("header", "explain"),
                            true,
                            move |_, window, cx| {
                                crate::commit_explain::explain(
                                    explain_target.clone(),
                                    explain_sha.clone(),
                                    subject.clone(),
                                    window,
                                    cx,
                                );
                            },
                        ))
                        .child(self.more_actions(&details.sha, cx))
                },
                cx.listener(|view, _, _, cx| {
                    view.message_expanded = !view.message_expanded;
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(if self.layout.read(cx).focused {
                        self.diff(window, cx)
                    } else {
                        split::panes(
                            Divider::Files,
                            &self.layout,
                            self.file_tree(details.files.len(), window, cx),
                            self.diff(window, cx),
                            window,
                            cx,
                        )
                        .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn file_tree(
        &self,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let scroll = window
            .use_keyed_state("history-files-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let files = self.tree.rows(&self.expanded).into_iter().map(|entry| {
            let path = entry.path;
            let folder = entry.directory;
            let selected = self.file.as_ref() == Some(&path);
            let row = div()
                .id(SharedString::from(format!("tree/{folder}/{path}")))
                .role(Role::Button)
                .aria_label(path.clone())
                .focusable()
                .tab_stop(true)
                .when(folder, |d| d.aria_expanded(self.expanded.contains(&path)))
                .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                .h(px(28.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(8.))
                .pr_2()
                .border_l(px(3.))
                .border_color(transparent_black())
                .hover(|d| d.bg(rgb(crate::palette::secondary())))
                .when(selected, |d| {
                    d.bg(rgb(crate::palette::elevated_selection()))
                        .border_color(rgb(crate::palette::accent()))
                })
                .when(folder, |d| {
                    d.child(tree_icon(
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
                        .child(tree_icon(if folder { "folder" } else { "file" }, 14.)),
                )
                .child(
                    div()
                        .truncate()
                        .when(!folder, |d| d.font(crate::fonts::mono()))
                        .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                        .child(entry.name.to_owned()),
                );
            let row = row.on_click(cx.listener(move |view, _, _, cx| {
                if folder {
                    if !view.expanded.remove(&path) {
                        view.expanded.insert(path.clone());
                    }
                    cx.notify();
                } else {
                    view.select_file(path.clone(), cx);
                }
            }));
            div().w_full().pl(px(12. * entry.depth as f32)).child(row)
        });
        let mut heading = div()
            .flex_none()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .border_b_1()
            .border_color(rgb(crate::palette::border()))
            .text_color(rgb(crate::palette::text_secondary()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Changed files {count}")),
            );
        if self.tree.has_folders() {
            let mut buttons = div().flex().flex_none();
            for (expand, label, symbol) in [
                (true, "Expand all folders", "unfold-vertical"),
                (false, "Collapse all folders", "fold-vertical"),
            ] {
                buttons = buttons.child(
                    div()
                        .id(label)
                        .role(Role::Button)
                        .aria_label(label)
                        .focusable()
                        .tab_stop(true)
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .hover(|d| d.bg(rgb(crate::palette::secondary())))
                        .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                        .child(tree_icon(symbol, 14.))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            if expand {
                                v.expanded = v
                                    .tree
                                    .all()
                                    .into_iter()
                                    .filter(|entry| entry.directory)
                                    .map(|entry| entry.path)
                                    .collect();
                            } else {
                                v.expanded.clear();
                            }
                            cx.notify();
                        })),
                );
            }
            heading = heading.child(buttons);
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(crate::palette::elevated()))
            .child(heading)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("files")
                            .size_full()
                            .py_1()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .children(files),
                    )
                    .child(crate::ui::vertical_scrollbar(
                        cx,
                        "history-files-scrollbar",
                        &scroll,
                    )),
            )
    }

    fn diff(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
        let file = self.file.clone().unwrap_or_default();
        let scroll = window
            .use_keyed_state(
                SharedString::from(format!(
                    "history-diff-scroll/{}/{}",
                    self.selected.as_deref().unwrap_or_default(),
                    file
                )),
                cx,
                |_, _| UniformListScrollHandle::new(),
            )
            .read(cx)
            .clone();
        if let Some(session) = &self.blame
            && self.file.as_deref() == Some(session.path.as_str())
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
        let blame_path = file.clone();
        crate::diff::viewer(
            cx,
            preview,
            file,
            None,
            self.split,
            cx.listener(|view, _, _, cx| {
                view.split = !view.split;
                cx.notify();
            }),
            Some(Box::new(cx.listener(move |view, _, _, cx| {
                view.open_blame(blame_path.clone(), cx);
            }))),
            Some(&scroll),
        )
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
}

impl Render for History {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chinese = crate::commit_header::chinese_ui();
        let list = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .when_some(self.capped_at, |d, n| {
                let text = crate::locale::graph_count("snapshotLimited", n as usize);
                d.child(
                    div()
                        .id("history-cap")
                        .role(Role::Paragraph)
                        .aria_label(text.clone())
                        .flex_none()
                        .px_3()
                        .py_1()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(rgb(0xf5a524))
                        .child(text),
                )
            })
            .when_some(self.page_error.as_ref(), |d, error| {
                let empty = self.commits.is_empty();
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_color(rgb(0xff383c))
                        .when(empty, |d| {
                            d.size_full().justify_center().px_4().text_size(px(14.))
                        })
                        .when(!empty, |d| {
                            d.flex_none()
                                .gap(px(3.))
                                .px_3()
                                .py_1()
                                .text_size(px(12.))
                                .line_height(px(15.))
                        })
                        .child(
                            div()
                                .id("history-load-error")
                                .role(Role::Paragraph)
                                .aria_label(error.clone())
                                .child(error.clone()),
                        )
                        .child(
                            gpui_kit::base::Button::new("retry-history")
                                .accessibility_label(if chinese { "重试" } else { "Retry" })
                                .when(!empty, |d| d.h(px(15.)).line_height(px(15.)))
                                .cursor_pointer()
                                .underline()
                                .child(if chinese { "重试" } else { "Retry" })
                                .on_click(cx.listener(|view, _, _, cx| view.page(cx))),
                        ),
                )
            });
        let list = if self.commits.is_empty() {
            list.when(self.page_error.is_none(), |d| {
                let text = crate::locale::graph(if self.paging { "loading" } else { "empty" });
                d.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(
                            div()
                                .id("history-state")
                                .role(Role::Paragraph)
                                .aria_label(text)
                                .line_height(px(20.))
                                .child(text),
                        ),
                )
            })
        } else {
            list.child(self.commit_list(cx))
        };
        let inspector = self.inspector(window, cx);
        if self.layout.read(cx).focused {
            return inspector;
        }
        split::panes(Divider::History, &self.layout, list, inspector, window, cx).into_any_element()
    }
}
