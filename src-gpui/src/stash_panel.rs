use crate::{empty, history::Repository, locale, stash_detail};
use gitwave_core::{application::use_cases::list_stashes, domain::stash::StashEntry};
use gpui_kit::{
    base::Button,
    component::{WindowExt, tooltip::Tooltip},
    prelude::*,
    *,
};

pub fn text(key: &str) -> &'static str {
    locale::changes("stash", key)
}

pub fn title(entry: &StashEntry) -> String {
    let message = if entry.message.is_empty() {
        text("noMessage")
    } else {
        &entry.message
    };
    format!("stash@{{{}}} · {message}", entry.index)
}

pub struct Panel {
    target: Repository,
    entries: Vec<StashEntry>,
    load: Option<Task<()>>,
    error: Option<String>,
    active: bool,
    watching_window: bool,
    closed: bool,
    detail: Option<StashEntry>,
}

impl Panel {
    pub fn new(target: Repository) -> Self {
        Self {
            target,
            entries: Vec::new(),
            load: None,
            error: None,
            active: false,
            watching_window: false,
            closed: false,
            detail: None,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.load = None;
        self.close_detail(cx);
    }

    pub fn inspecting(&self, entry: &StashEntry) -> bool {
        self.active && self.detail.as_ref() == Some(entry)
    }

    pub fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.detail = None;
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        let target = self.target.clone();
        let work = cx.background_executor().spawn(async move {
            list_stashes(&target.core, &target.workspace, Some(&target.repo))
        });
        self.load = Some(cx.spawn(async move |owner, cx| {
            let result = work.await;
            _ = owner.update(cx, |view, cx| {
                view.load = None;
                match result {
                    Ok(entries) => {
                        if entries.is_empty() {
                            view.closed = false;
                        }
                        view.entries = entries;
                        view.error = None;
                    }
                    Err(error) => view.error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        }));
    }

    fn show(&mut self, entry: StashEntry, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active || window.has_active_dialog(cx) {
            return;
        }
        self.detail = Some(entry.clone());
        stash_detail::open(self.target.clone(), entry, cx.entity(), window, cx);
        cx.notify();
    }

    fn row(&self, entry: &StashEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = title(entry);
        let short_oid = entry.oid.chars().take(7).collect::<String>();
        let selected = self.detail.as_ref() == Some(entry);
        let open_row = entry.clone();
        let view = entry.clone();
        let view_label = format!("{} stash@{{{}}}", text("view"), entry.index);
        div()
            .id(("stash-entry", entry.index as usize))
            .min_w_0()
            .child(
                Button::new("show-stash")
                    .accessibility_label(heading.clone())
                    .w_full()
                    .min_w_0()
                    .h(px(36.))
                    .pl(px(15.))
                    .pr_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(selected, |row| row.bg(rgb(0xd5e2ef)))
                    .hover(|row| row.bg(rgb(0xe4e4e6)))
                    .focus_visible(|row| row.border_1().border_color(rgb(0x0485f7)))
                    .child(
                        svg()
                            .path("icons/archive.svg")
                            .size(px(14.))
                            .flex_none()
                            .text_color(rgb(0x0485f7)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(heading))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font(crate::fonts::mono())
                                    .text_color(rgb(0x85858b))
                                    .child(short_oid),
                            ),
                    )
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.show(open_row.clone(), window, cx)
                    })),
            )
            .child(
                div().flex().pl(px(32.)).pr_3().pb(px(6.)).child(
                    Button::new("stash-view")
                        .accessibility_label(view_label)
                        .when(self.detail.is_none(), |button| {
                            button.tooltip(|window, cx| {
                                Tooltip::new(text("viewTooltip")).build(window, cx)
                            })
                        })
                        .h(px(20.))
                        .flex_none()
                        .px_1p5()
                        .rounded(px(4.))
                        .text_size(px(11.))
                        .text_color(rgb(0x535359))
                        .hover(|button| button.bg(rgb(0xdfdfdf)))
                        .focus_visible(|button| button.border_1().border_color(rgb(0x0485f7)))
                        .child(text("view"))
                        .on_click(cx.listener(move |panel, _, window, cx| {
                            panel.show(view.clone(), window, cx)
                        })),
                ),
            )
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.watching_window {
            self.watching_window = true;
            cx.observe_window_activation(window, |panel, window, cx| {
                if window.is_window_active() && panel.load.is_none() {
                    panel.refresh(cx);
                }
            })
            .detach();
            cx.observe_window_visibility(window, |panel, visibility, _, cx| {
                if visibility == WindowVisibility::Visible && panel.load.is_none() {
                    panel.refresh(cx);
                }
            })
            .detach();
        }
        let label = text("title");
        if self.entries.is_empty() && self.error.is_none() {
            return empty::section_title(label).flex_none();
        }
        let expanded = !self.closed;
        let mut content = div()
            .id("stash-entries")
            .role(Role::Region)
            .aria_label(label)
            .max_h(px(250.))
            .overflow_y_scroll();
        if let Some(error) = &self.error {
            content = content.child(
                div()
                    .px_3()
                    .py_1p5()
                    .text_color(rgb(0xc53e51))
                    .child(error.clone()),
            );
        }
        if expanded {
            for entry in &self.entries {
                content = content.child(self.row(entry, cx));
            }
        }
        div()
            .flex_none()
            .child(empty::disclosure(
                label,
                expanded,
                cx.listener(|view, _, _, cx| {
                    view.closed = !view.closed;
                    cx.notify();
                }),
            ))
            .when(expanded, |section| section.child(content))
    }
}
