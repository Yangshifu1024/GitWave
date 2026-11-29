//! Compare two commits and page through a path's first-parent history.
use crate::{
    diff::Patch,
    history::{History, Repository},
};
use gitwave_core::application::use_cases::{
    DiffPreviewRequest, get_diff_preview, get_path_history_page,
};
use gpui_kit::{
    component::{
        WindowExt,
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::*,
    *,
};
use std::sync::Arc;

fn button(
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    let label = label.into();
    gpui_kit::base::Button::new(label.clone())
        .disabled(!enabled)
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(0xcbcbcf))
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .hover(|d| d.bg(rgb(0xdfdfdf)))
        .focus_visible(|d| d.border_color(rgb(0x0485f7)))
        .when(!enabled, |d| d.opacity(0.45))
        .accessibility_label(label.clone())
        .child(label)
        .on_click(on_click)
}

pub fn toolbar(
    target: &Repository,
    sha: &str,
    path: Option<&str>,
    base: Option<&str>,
    cx: &Context<History>,
) -> Div {
    let new_base = sha.to_owned();
    let label = format!(
        "Compare to selected commit {}",
        base.unwrap_or_default().chars().take(7).collect::<String>()
    );
    let pair = [base.unwrap_or_default().to_owned(), sha.to_owned()];
    let for_compare = target.clone();
    let for_path = target.clone();
    let owner = cx.weak_entity();
    let path = path.map(str::to_string);
    let start = sha.to_owned();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .border_b_1()
        .border_color(rgb(0xdbdbdd))
        .child(
            button(
                "Use as comparison base",
                true,
                cx.listener(move |v, _, _, cx| {
                    v.comparison_base = Some(new_base.clone());
                    cx.notify();
                }),
            )
            .border_color(transparent_black()),
        )
        .child(button(
            label,
            base.is_some_and(|b| b != sha),
            move |_, w, cx| {
                let panel = cx.new(|cx| Compare::new(for_compare.clone(), pair.clone(), cx));
                dialog(w, cx, "Compare to selected commit", panel);
            },
        ))
        .child(button("Path history", path.is_some(), move |_, w, cx| {
            let Some(path) = path.clone() else { return };
            let panel =
                cx.new(|cx| PathLog::new(for_path.clone(), owner.clone(), start.clone(), path, cx));
            dialog(w, cx, "Path history", panel);
        }))
}

fn dialog<V: Render>(window: &mut Window, cx: &mut App, title: &'static str, panel: Entity<V>) {
    window.open_dialog(cx, move |d, window, _| {
        let width = f32::from(window.viewport_size().width) * 0.92;
        d.title(title)
            .centered()
            .bg(rgb(0xf4f4f5))
            .rounded(px(12.))
            .border_color(rgb(0xdbdbdd))
            .width(px(width.min(1200.)))
            .child(panel.clone())
    });
}

struct PathLog {
    target: Repository,
    owner: WeakEntity<History>,
    path: String,
    next: Option<String>,
    rows: Vec<(String, String)>,
    busy: bool,
    error: Option<String>,
}
impl PathLog {
    fn new(
        target: Repository,
        owner: WeakEntity<History>,
        start: String,
        path: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut state = Self {
            target,
            owner,
            path,
            next: Some(start),
            rows: vec![],
            busy: false,
            error: None,
        };
        state.load(cx);
        state
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(start) = self.next.clone() else {
            return;
        };
        self.busy = true;
        self.error = None;
        let target = self.target.clone();
        let path = self.path.clone();
        let task = cx.background_executor().spawn(async move {
            get_path_history_page(&target.core, &target.workspace, &target.repo, &start, &path)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                v.busy = false;
                match result {
                    Ok(page) => {
                        v.rows.extend(page.entries);
                        v.next = page.next;
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
impl Render for PathLog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div()
            .id("path-entries")
            .max_h(window.viewport_size().height * 0.5)
            .overflow_y_scroll();
        for (oid, subject) in &self.rows {
            let oid = oid.clone();
            let owner = self.owner.clone();
            list = list.child(
                div()
                    .id(SharedString::from(oid.clone()))
                    .role(Role::Button)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .text_left()
                    .line_height(px(24.))
                    .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                    .child(format!(
                        "{} {subject}",
                        oid.chars().take(7).collect::<String>()
                    ))
                    .on_click(move |_, w, cx| {
                        w.close_dialog(cx);
                        _ = owner.update(cx, |v, cx| v.locate(oid.clone(), cx));
                    }),
            );
        }
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(format!(
                "Exact path along first parents from this commit. Earlier names are separate.  {}",
                self.path
            ))
            .child(list)
            .when(self.busy, |d| d.child("Loading diff…"))
            .when(
                !self.busy && self.error.is_none() && self.rows.is_empty(),
                |d| d.child("No matches in the scanned commits."),
            )
            .when_some(self.error.as_ref(), |d, e| {
                d.child(e.clone()).child(button(
                    "Retry",
                    true,
                    cx.listener(|v, _, _, cx| v.load(cx)),
                ))
            })
            .when(self.error.is_none() && self.next.is_some(), |d| {
                d.child(button(
                    "Continue searching older commits",
                    !self.busy,
                    cx.listener(|v, _, _, cx| v.load(cx)),
                ))
            })
    }
}

struct Compare {
    target: Repository,
    pair: [String; 2],
    files: Arc<[String]>,
    selected: Option<String>,
    patch: Option<Arc<Patch>>,
    ready: bool,
    expanded_path: Option<String>,
    request: u64,
    error: Option<String>,
}
impl Compare {
    fn new(target: Repository, pair: [String; 2], cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            target,
            pair,
            files: Arc::from([]),
            selected: None,
            patch: None,
            ready: false,
            expanded_path: None,
            request: 0,
            error: None,
        };
        v.load_files(cx);
        v
    }
    fn load_files(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let t = self.target.clone();
        let pair = self.pair.clone();
        let task = cx.background_executor().spawn(async move {
            let req = DiffPreviewRequest {
                compare: Some(pair),
                path: None,
                commit_oid: None,
                staged: None,
                stash_oid: None,
                expanded: false,
            };
            get_diff_preview(&t.core, &t.workspace, &t.repo, &req)
                .map(|p| p.diff.files.into_iter().map(|f| f.path).collect::<Vec<_>>())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                match result {
                    Ok(files) => {
                        v.ready = true;
                        v.files = files.into();
                        if let Some(path) = v.files.first().cloned() {
                            v.select(path, false, cx);
                        }
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn select(&mut self, path: String, enlarge: bool, cx: &mut Context<Self>) {
        self.request += 1;
        let id = self.request;
        self.selected = Some(path.clone());
        self.patch = None;
        if enlarge {
            self.expanded_path = Some(path.clone());
        }
        let expanded = self.expanded_path.as_ref() == Some(&path);
        self.error = None;
        let t = self.target.clone();
        let pair = self.pair.clone();
        let task = cx.background_executor().spawn(async move {
            let req = DiffPreviewRequest {
                compare: Some(pair),
                path: Some(path),
                commit_oid: None,
                staged: None,
                stash_oid: None,
                expanded,
            };
            get_diff_preview(&t.core, &t.workspace, &t.repo, &req).map(|p| Arc::new(Patch::from(p)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |v, cx| {
                if v.request != id {
                    return;
                }
                match result {
                    Ok(p) => v.patch = Some(p),
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = div().flex().flex_col().gap_2().child(format!(
            "{} → {}",
            &self.pair[0][..12],
            &self.pair[1][..12]
        ));
        if let Some(path) = &self.selected {
            let files = self.files.clone();
            let selected = path.clone();
            let owner = cx.weak_entity();
            panel = panel.child(
                Button::new("compare-file")
                    .accessibility_label("Changed file")
                    .label(path.clone())
                    .dropdown_caret(true)
                    .w_full()
                    .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                        files
                            .iter()
                            .fold(menu, |m, path| {
                                let owner = owner.clone();
                                let path = path.clone();
                                m.item(
                                    PopupMenuItem::new(path.clone())
                                        .checked(path == selected)
                                        .on_click(move |_, _, cx| {
                                            _ = owner.update(cx, |v, cx| {
                                                v.select(path.clone(), false, cx)
                                            });
                                        }),
                                )
                            })
                            .scrollable(true)
                    }),
            );
        }
        if let Some(e) = &self.error {
            return panel.child(e.clone()).child(button(
                "Retry",
                true,
                cx.listener(|v, _, _, cx| {
                    if let Some(path) = v.selected.clone() {
                        v.select(path, false, cx);
                    } else {
                        v.load_files(cx);
                    }
                }),
            ));
        }
        if self.ready && self.files.is_empty() {
            return panel.child("No file changes in this commit");
        }
        let Some(patch) = &self.patch else {
            return panel.child("Loading diff…");
        };
        if patch.truncated {
            panel = panel
                .child(if patch.too_large {
                    "This file exceeds the preview size limit."
                } else {
                    "Preview truncated to keep scrolling responsive."
                })
                .when(self.expanded_path.as_ref() != self.selected.as_ref(), |d| {
                    d.child(button(
                        "Load a larger preview",
                        true,
                        cx.listener(|v, _, _, cx| {
                            if let Some(path) = v.selected.clone() {
                                v.select(path, true, cx);
                            }
                        }),
                    ))
                });
        }
        if patch.unified_rows() == 0 {
            return panel.when(!patch.truncated, |d| {
                d.child("No text preview (binary, metadata-only, or preview limit).")
            });
        }
        panel.child(
            div()
                .h(px((patch.unified_rows() as f32 * 20.).clamp(40., 560.)))
                .min_h_0()
                .child(patch.render(false)),
        )
    }
}
