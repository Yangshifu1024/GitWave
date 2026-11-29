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
    window.open_dialog(cx, move |d, w, cx| {
        if first.replace(false) {
            focus.focus(w, cx);
        }
        crate::ui::dialog_surface(d, w, "Search commits", 0.9, 640., search.clone())
    });
}

struct Search {
    target: Repository,
    owner: WeakEntity<History>,
    input: Entity<InputState>,
    query: String,
    rows: Vec<CommitSummary>,
    cursor: Option<String>,
    scanned: u32,
    total: u32,
    capped: bool,
    busy: bool,
    error: Option<String>,
    request: Option<Task<()>>,
    generation: u64,
}
impl Search {
    fn new(
        target: Repository,
        owner: WeakEntity<History>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Commit message, author or SHA"));
        cx.subscribe_in(&input, window, |v, input, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Change) {
                let query = input.read(cx).value().trim().to_owned();
                if v.query != query {
                    v.change(query, cx);
                }
            } else if matches!(e, InputEvent::Focus | InputEvent::Blur) {
                cx.notify();
            }
        })
        .detach();
        Self {
            target,
            owner,
            input,
            query: String::new(),
            rows: vec![],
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
    fn change(&mut self, query: String, cx: &mut Context<Self>) {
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
    fn fetch(&mut self, debounce: bool, cx: &mut Context<Self>) {
        if self.busy || self.query.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        let generation = self.generation;
        let t = self.target.clone();
        let query = self.query.clone();
        let cursor = self.cursor.clone();
        self.request = Some(cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
            }
            let result = cx
                .background_executor()
                .spawn(async move { t.commit_page(30, Some(&query), cursor.as_deref()) })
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
        let mut results = div()
            .id("search-results")
            .max_h(window.viewport_size().height * 0.45)
            .overflow_y_scroll();
        for row in &self.rows {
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
                    .text_color(rgb(0x1b1b1d))
                    .border_l(px(3.))
                    .border_color(transparent_black())
                    .px_2()
                    .gap_2()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(0xdfdfdf)))
                    .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                    .child(
                        div()
                            .font(crate::fonts::mono())
                            .text_color(rgb(0x85858b))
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
        let more = if self.error.is_some() {
            "Retry"
        } else {
            "Continue searching older commits"
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(6.))
            .child(
                Input::new(&self.input)
                    .role(Role::SearchInput)
                    .aria_label("Search commits")
                    .cleanable(true)
                    .focus_bordered(false)
                    .rounded(px(6.))
                    .bg(rgb(0xf4f4f5))
                    .border_color(rgb(0xcbcbcf))
                    .px(px(8.))
                    .when(
                        self.input.read(cx).focus_handle(cx).is_focused(window),
                        |d| {
                            d.border_color(rgb(0xf4f4f5)).shadow(vec![
                                BoxShadow::new(px(0.), px(0.), rgb(0x0485f7).into())
                                    .spread_radius(px(2.)),
                            ])
                        },
                    )
                    .text_size(px(14.))
                    .h(px(32.))
                    .prefix(icon("search", 16.)),
            )
            .child(results)
            .when(self.busy, |d| {
                d.child(
                    div()
                        .id("search-loading")
                        .role(Role::Status)
                        .aria_label("Searching commits…")
                        .child("Searching commits…"),
                )
            })
            .when_some(self.error.as_ref(), |d, e| {
                d.child(
                    div()
                        .id("search-error")
                        .role(Role::Alert)
                        .aria_label(e.clone())
                        .child(e.clone()),
                )
            })
            .when(
                !self.query.is_empty()
                    && !self.busy
                    && self.error.is_none()
                    && self.rows.is_empty(),
                |d| {
                    d.child(
                        div()
                            .id("no-search-results")
                            .role(Role::Status)
                            .aria_label("No matches in the commits searched.")
                            .child("No matches in the commits searched."),
                    )
                },
            )
            .when(self.total > 0, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0x85858b))
                        .child(format!(
                            "Searched {} of {} commits",
                            self.scanned, self.total
                        )),
                )
            })
            .when(self.capped, |d| {
                d.child(format!(
                    "Search limited to the most recent {} commits.",
                    self.total
                ))
            })
            .when(self.error.is_some() || self.cursor.is_some(), |d| {
                d.child(crate::ui::button(
                    more,
                    !self.busy,
                    cx.listener(|v, _, _, cx| v.fetch(false, cx)),
                ))
            })
    }
}
