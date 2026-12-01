use crate::{
    empty, history::Repository, locale, repository::RepoView, stash_confirm, stash_detail, status,
};
use gitwave_core::{
    application::use_cases::{list_stashes, selected_repo_path},
    domain::{
        error::AppError,
        error_codes::git::STASH_LIST_CHANGED,
        stash::{StashAction, StashEntry},
    },
    infrastructure::git::working_copy,
};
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

pub fn action_text(action: StashAction) -> (&'static str, &'static str, &'static str) {
    match action {
        StashAction::Apply => (text("apply"), text("applyTooltip"), text("applied")),
        StashAction::Pop => (text("pop"), text("popTooltip"), text("popped")),
        StashAction::Drop => (text("drop"), text("dropTooltip"), text("dropped")),
    }
}

#[derive(PartialEq, Eq)]
enum Phase {
    Preparing,
    Confirming,
    Writing,
    Reporting { stale: bool },
}

struct Request {
    id: u64,
    entry: StashEntry,
    action: StashAction,
    from_detail: bool,
    phase: Phase,
}

pub struct Panel {
    target: Repository,
    owner: WeakEntity<RepoView>,
    entries: Vec<StashEntry>,
    load: Option<Task<()>>,
    error: Option<String>,
    active: bool,
    watching_window: bool,
    closed: bool,
    detail: Option<StashEntry>,
    request: Option<Request>,
    next_request: u64,
}

impl Panel {
    pub fn new(target: Repository, owner: WeakEntity<RepoView>) -> Self {
        Self {
            target,
            owner,
            entries: Vec::new(),
            load: None,
            error: None,
            active: false,
            watching_window: false,
            closed: false,
            detail: None,
            request: None,
            next_request: 0,
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh(cx);
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.load = None;
        if self
            .request
            .as_ref()
            .is_some_and(|request| request.phase != Phase::Writing)
        {
            self.request = None;
        }
        self.close_detail(cx);
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn inspecting(&self, entry: &StashEntry) -> bool {
        self.active && self.detail.as_ref() == Some(entry)
    }

    pub fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.detail = None;
        if self
            .request
            .as_ref()
            .is_some_and(|request| request.from_detail && request.phase != Phase::Writing)
        {
            self.request = None;
        }
        cx.notify();
    }

    fn can_write(&self, cx: &App) -> bool {
        self.owner
            .upgrade()
            .is_some_and(|owner| owner.read(cx).can_save_stash(cx))
    }

    pub fn can_request(&self, cx: &App) -> bool {
        self.active && self.request.is_none() && self.can_write(cx)
    }

    pub fn request_action(
        &mut self,
        entry: StashEntry,
        action: StashAction,
        from_detail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_request(cx)
            || if from_detail {
                !self.inspecting(&entry)
            } else {
                window.has_active_dialog(cx)
            }
        {
            return;
        }
        self.next_request += 1;
        let id = self.next_request;
        let phase = if action == StashAction::Drop {
            Phase::Confirming
        } else {
            Phase::Preparing
        };
        self.request = Some(Request {
            id,
            entry: entry.clone(),
            action,
            from_detail,
            phase,
        });
        cx.notify();
        if action == StashAction::Drop {
            stash_confirm::open(
                cx.entity(),
                id,
                entry,
                from_detail,
                stash_confirm::Kind::Delete(self.target.clone()),
                window,
                cx,
            );
            return;
        }

        let target = self.target.clone();
        let check = cx.background_executor().spawn(async move {
            let path = selected_repo_path(&target.core, &target.workspace, &target.repo)?;
            let repo = target.core.open_repo(&path)?;
            working_copy::status(&repo, &target.repo).map(|copy| copy.files.len())
        });
        cx.spawn_in(window, async move |panel, cx| {
            let reply = check.await;
            _ = panel.update_in(cx, |view, window, cx| {
                if !view
                    .request
                    .as_ref()
                    .is_some_and(|request| request.id == id)
                {
                    return;
                }
                if !from_detail && window.has_active_dialog(cx) {
                    view.clear_request(cx);
                    return;
                }
                match reply {
                    Ok(0) => view.execute(id, window, cx),
                    Ok(count) => {
                        if let Some(request) = view.request.as_mut() {
                            request.phase = Phase::Confirming;
                        }
                        stash_confirm::open(
                            cx.entity(),
                            id,
                            entry,
                            from_detail,
                            stash_confirm::Kind::Dirty(count),
                            window,
                            cx,
                        );
                    }
                    Err(error) => view.report_error(id, error, window, cx),
                }
            });
        })
        .detach();
    }

    pub fn confirming(&self, id: u64) -> bool {
        self.active
            && self
                .request
                .as_ref()
                .is_some_and(|r| r.id == id && r.phase == Phase::Confirming)
    }

    pub fn prompt_open(&self, id: u64) -> bool {
        self.active
            && self.request.as_ref().is_some_and(|request| {
                request.id == id
                    && matches!(request.phase, Phase::Confirming | Phase::Reporting { .. })
            })
    }

    pub fn dismiss_prompt(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.prompt_open(id) {
            return;
        }
        let close_detail = self.request.as_ref().is_some_and(|request| {
            matches!(request.phase, Phase::Reporting { stale: true })
                && self.detail.as_ref() == Some(&request.entry)
        });
        self.clear_request(cx);
        if close_detail {
            self.close_detail(cx);
        }
    }

    fn clear_request(&mut self, cx: &mut Context<Self>) {
        self.request = None;
        cx.notify();
    }

    pub fn execute(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self
            .request
            .as_mut()
            .filter(|r| r.id == id && matches!(r.phase, Phase::Preparing | Phase::Confirming))
        else {
            return;
        };
        let action = request.action;
        let entry = request.entry.clone();
        let Some(task) = self
            .owner
            .update(cx, |owner, cx| {
                owner.start_stash_action(entry.clone(), action, cx)
            })
            .ok()
            .flatten()
        else {
            self.clear_request(cx);
            status::notice(
                locale::label(
                    "The repository is busy. Try again.",
                    "仓库正在执行操作，请重试。",
                ),
                false,
                cx,
            );
            return;
        };
        request.phase = Phase::Writing;
        cx.notify();
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            _ = owner.update(cx, |owner, cx| owner.finish_stash_action(cx));
            _ = panel.update_in(cx, |view, window, cx| {
                view.refresh(cx);
                match result {
                    Ok(()) => {
                        view.clear_request(cx);
                        if action != StashAction::Apply && view.detail.as_ref() == Some(&entry) {
                            view.close_detail(cx);
                        }
                        status::notice(action_text(action).2, true, cx);
                    }
                    Err(error) => view.report_error(id, error, window, cx),
                }
            });
        })
        .detach();
    }

    fn report_error(
        &mut self,
        id: u64,
        error: AppError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.request.as_mut().filter(|request| request.id == id) else {
            return;
        };
        let message = locale::app_error(&error);
        let from_detail = self.detail.as_ref() == Some(&request.entry);
        if self.active && (from_detail || !window.has_active_dialog(cx)) {
            request.phase = Phase::Reporting {
                stale: error.code() == STASH_LIST_CHANGED,
            };
            let entry = request.entry.clone();
            stash_confirm::open(
                cx.entity(),
                id,
                entry,
                from_detail,
                stash_confirm::Kind::Error(message),
                window,
                cx,
            );
            cx.notify();
        } else {
            self.clear_request(cx);
            status::notice(message, false, cx);
        }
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
        let available = self.can_request(cx);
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
                    .when(selected, |row| row.bg(rgb(crate::palette::selection())))
                    .when(!selected, |row| {
                        row.hover(|row| row.bg(rgb(crate::palette::elevated())))
                    })
                    .focus_visible(|row| row.border_1().border_color(rgb(crate::palette::accent())))
                    .child(
                        svg()
                            .path("icons/archive.svg")
                            .size(px(14.))
                            .flex_none()
                            .text_color(rgb(crate::palette::accent())),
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
                                    .text_color(rgb(crate::palette::text_muted()))
                                    .child(short_oid),
                            ),
                    )
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.show(open_row.clone(), window, cx)
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .pl(px(32.))
                    .pr_3()
                    .pb(px(6.))
                    .overflow_hidden()
                    .child(
                        Button::new("stash-view")
                            .accessibility_label(view_label)
                            .disabled(self.request.is_some())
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
                            .hover(|button| button.bg(rgb(crate::palette::secondary())))
                            .focus_visible(|button| {
                                button
                                    .border_1()
                                    .border_color(rgb(crate::palette::accent()))
                            })
                            .child(text("view"))
                            .on_click(cx.listener(move |panel, _, window, cx| {
                                panel.show(view.clone(), window, cx)
                            })),
                    )
                    .children(
                        [StashAction::Apply, StashAction::Pop, StashAction::Drop].map(|action| {
                            let (label, hint, _) = action_text(action);
                            let request = entry.clone();
                            let danger = action == StashAction::Drop;
                            Button::new(label)
                                .accessibility_label(format!("{label} stash@{{{}}}", entry.index))
                                .when(self.detail.is_none(), |button| {
                                    button.tooltip(move |window, cx| {
                                        Tooltip::new(hint).build(window, cx)
                                    })
                                })
                                .disabled(!available)
                                .when(!available, |button| button.opacity(0.45))
                                .flex_none()
                                .h(px(20.))
                                .px_1p5()
                                .rounded(px(4.))
                                .text_size(px(11.))
                                .text_color(rgb(if danger { 0xc53e51 } else { 0x535359 }))
                                .hover(move |button| {
                                    button.bg(rgb(if danger {
                                        0xf8dbe0
                                    } else {
                                        crate::palette::secondary()
                                    }))
                                })
                                .focus_visible(|button| {
                                    button
                                        .border_1()
                                        .border_color(rgb(crate::palette::accent()))
                                })
                                .child(label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.request_action(request.clone(), action, false, window, cx);
                                }))
                        }),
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
                None,
                cx.listener(|view, _, _, cx| {
                    view.closed = !view.closed;
                    cx.notify();
                }),
            ))
            .when(expanded, |section| section.child(content))
    }
}
