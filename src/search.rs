//! Repository-scoped native History search with the same paging/debounce as HistorySearch.tsx.
use crate::history::{History, Repository, icon};
use gitwave_core::domain::history::CommitSummary;
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{cell::Cell, time::Duration};

pub fn open(target: Repository, owner: WeakEntity<History>, window: &mut Window, cx: &mut App) {
    let search = cx.new(|cx| Search::new(target, owner, window, cx));
    let focus = search.read(cx).input.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |d, w, cx| {
        if first.replace(false) {
            focus.focus(w, cx);
        }
        crate::ui::dialog_surface(
            cx,
            d,
            w,
            crate::locale::workbench("search"),
            0.9,
            640.,
            search.clone(),
        )
    });
}

struct Search {
    owner: WeakEntity<History>,
    input: Entity<InputState>,
    matches: Entity<CommitMatches>,
}

impl Search {
    fn new(
        target: Repository,
        owner: WeakEntity<History>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::locale::workbench("searchHint"))
        });
        let matches = cx.new(|_| CommitMatches::new(Some(target), 30, Duration::from_millis(250)));
        cx.observe(&matches, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&input, window, |v, input, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Change) {
                let query = input.read(cx).value().trim().to_owned();
                v.matches.update(cx, |search, cx| search.change(query, cx));
            } else if matches!(e, InputEvent::Focus | InputEvent::Blur) {
                cx.notify();
            }
        })
        .detach();
        Self {
            owner,
            input,
            matches,
        }
    }
}

pub(crate) struct CommitMatches {
    target: Option<Repository>,
    page_size: u32,
    delay: Duration,
    pub(crate) query: String,
    pub(crate) rows: Vec<CommitSummary>,
    pub(crate) cursor: Option<String>,
    pub(crate) scanned: u32,
    pub(crate) total: u32,
    pub(crate) capped: bool,
    pub(crate) busy: bool,
    pub(crate) error: Option<String>,
    request: Option<Task<()>>,
    generation: u64,
}

impl CommitMatches {
    pub(crate) fn new(target: Option<Repository>, page_size: u32, delay: Duration) -> Self {
        Self {
            target,
            page_size,
            delay,
            query: String::new(),
            rows: Vec::new(),
            cursor: None,
            scanned: 0,
            total: 0,
            capped: false,
            busy: false,
            error: None,
            request: None,
            generation: 0,
        }
    }
    pub(crate) fn rebind(&mut self, target: Option<Repository>, cx: &mut Context<Self>) {
        self.target = target;
        self.change(String::new(), cx);
    }

    pub(crate) fn change(&mut self, query: String, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.generation += 1;
        self.request = None;
        self.query = query;
        self.rows.clear();
        self.cursor = None;
        self.scanned = 0;
        self.total = 0;
        self.capped = false;
        self.error = None;
        self.busy = false;
        if !self.query.is_empty() {
            self.fetch(true, cx);
        }
        cx.notify();
    }
    pub(crate) fn fetch(&mut self, debounce: bool, cx: &mut Context<Self>) {
        let Some(target) = self.target.as_ref() else {
            return;
        };
        if self.busy || self.query.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        let generation = self.generation;
        let target = target.clone();
        let limit = self.page_size;
        let delay = self.delay;
        let query = self.query.clone();
        let cursor = self.cursor.clone();
        self.request = Some(cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor().timer(delay).await;
            }
            let result = cx
                .background_executor()
                .spawn(async move { target.commit_page(limit, Some(&query), cursor.as_deref()) })
                .await;
            _ = this.update(cx, |v, cx| {
                if generation != v.generation {
                    return;
                }
                v.busy = false;
                match result {
                    Ok((page, replace)) => {
                        if replace {
                            v.rows.clear();
                        }
                        v.rows.extend(page.commits);
                        v.cursor = page.next_cursor;
                        v.scanned = page.scanned;
                        v.total = page.snapshot_size;
                        v.capped = page.snapshot_truncated;
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
impl Render for Search {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let matches = self.matches.read(cx);
        let mut results = div()
            .id("search-results")
            .max_h(window.viewport_size().height * 0.45)
            .overflow_y_scroll();
        for row in &matches.rows {
            let sha = row.sha.clone();
            let short_sha = sha.chars().take(7).collect::<String>();
            let owner = self.owner.clone();
            results = results.child(
                div()
                    .id(SharedString::from(sha.clone()))
                    .role(Role::Button)
                    .aria_label(format!("{} {}", short_sha, row.message_summary))
                    .focusable()
                    .tab_stop(true)
                    .h(px(28.))
                    .text_size(px(12.))
                    .text_color(rgb(crate::palette::text_primary()))
                    .border_l(px(3.))
                    .border_color(transparent_black())
                    .px_2()
                    .gap_2()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(crate::palette::secondary())))
                    .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                    .child(
                        div()
                            .font(crate::fonts::mono())
                            .text_color(rgb(crate::palette::text_muted()))
                            .child(short_sha),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(row.message_summary.clone()),
                    )
                    .on_click(move |_, w, cx| {
                        w.close_dialog(cx);
                        _ = owner.update(cx, |v, cx| v.locate(sha.clone(), cx));
                    }),
            );
        }
        let more = if matches.error.is_some() {
            crate::locale::common("retry")
        } else {
            crate::locale::palette("continueSearch")
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(6.))
            .child(
                Input::new(&self.input)
                    .role(Role::SearchInput)
                    .aria_label(crate::locale::workbench("search"))
                    .cleanable(true)
                    .focus_bordered(false)
                    .rounded(px(6.))
                    .bg(rgb(crate::palette::elevated()))
                    .border_color(rgb(crate::palette::border_default()))
                    .px(px(8.))
                    .when(
                        self.input.read(cx).focus_handle(cx).is_focused(window),
                        |d| {
                            d.border_color(rgb(crate::palette::elevated())).shadow(vec![
                                BoxShadow::new(
                                    px(0.),
                                    px(0.),
                                    rgb(crate::palette::accent()).into(),
                                )
                                .spread_radius(px(2.)),
                            ])
                        },
                    )
                    .text_size(px(14.))
                    .h(px(32.))
                    // The caret still follows the system direction. The
                    // magnifier and the clear control stay on the physical
                    // left and right, as they do in the web search field.
                    .flex_row()
                    .text_align(TextAlign::Left)
                    .prefix(icon("search", 16.)),
            )
            .child(results)
            .when(matches.busy, |d| {
                d.child(
                    div()
                        .id("search-loading")
                        .role(Role::Status)
                        .aria_label(crate::locale::palette("searchingCommits"))
                        .child(crate::locale::palette("searchingCommits")),
                )
            })
            .when_some(matches.error.as_ref(), |d, e| {
                d.child(
                    div()
                        .id("search-error")
                        .role(Role::Alert)
                        .aria_label(e.clone())
                        .child(e.clone()),
                )
            })
            .when(
                !matches.query.is_empty()
                    && !matches.busy
                    && matches.error.is_none()
                    && matches.rows.is_empty(),
                |d| {
                    d.child(
                        div()
                            .id("no-search-results")
                            .role(Role::Status)
                            .aria_label(crate::locale::workbench("noSearchResults"))
                            .child(crate::locale::workbench("noSearchResults")),
                    )
                },
            )
            .when(matches.total > 0, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(
                            crate::locale::palette("searchProgress")
                                .replace("{{scanned}}", &matches.scanned.to_string())
                                .replace("{{total}}", &matches.total.to_string()),
                        ),
                )
            })
            .when(matches.capped, |d| {
                d.child(
                    crate::locale::workbench("searchLimit")
                        .replace("{{count}}", &matches.total.to_string()),
                )
            })
            .when(matches.error.is_some() || matches.cursor.is_some(), |d| {
                d.child(crate::ui::button(
                    cx,
                    more,
                    !matches.busy,
                    cx.listener(|v, _, _, cx| {
                        v.matches.update(cx, |matches, cx| matches.fetch(false, cx));
                    }),
                ))
            })
    }
}
