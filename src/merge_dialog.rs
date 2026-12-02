//! Confirm how a local branch should be merged into the displayed HEAD.
use crate::{history::Repository, locale, repository::RepoView, ui};
use gitwave_core::application::branch_checkout::merge::{MergePlan, prepare_merge};
use gpui_kit::{
    component::{
        IndexPath, WindowExt,
        dialog::DialogButtonProps,
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    prelude::*,
    *,
};
use std::sync::Arc;

fn text(key: &str) -> &'static str {
    locale::branches(&format!("merge.{key}"))
}

pub(crate) fn open(
    owner: Entity<RepoView>,
    target: Repository,
    incoming: (String, String),
    current: (String, String),
    window: &mut Window,
    cx: &mut App,
) {
    let heading = cx.focus_handle();
    let initial = heading.clone();
    let cancel = cx.focus_handle();
    let confirm = cx.focus_handle();
    let close = cx.focus_handle();
    let state = cx.new(|cx| {
        let options = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec![text("optionAuto"), text("optionNoFf")]),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        cx.subscribe(&options, |v: &mut Form, _, event, cx| {
            if let SelectEvent::Confirm(Some(option)) = event {
                v.no_ff = *option == text("optionNoFf");
                cx.notify();
            }
        })
        .detach();
        cx.observe_in(&owner, window, |form: &mut Form, owner, window, cx| {
            if !owner.read(cx).is_active() && form.open {
                form.close();
                window.close_dialog(cx);
            }
            cx.notify();
        })
        .detach();
        Form {
            owner,
            plan: None,
            preview_task: None,
            error: None,
            name: incoming.0.clone(),
            current: if current.0 == "(detached)" {
                "—".to_owned()
            } else {
                current.0.clone()
            },
            options,
            no_ff: false,
            open: true,
            cancel: cancel.clone(),
            confirm: confirm.clone(),
        }
    });
    let form = state.clone();
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let submitted = form.clone();
        let closed = form.clone();
        let (cancel, confirm, close) = (cancel.clone(), confirm.clone(), close.clone());
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .rounded(px(12.))
            .bg(rgb(crate::palette::elevated()))
            .border_color(rgb(crate::palette::border()))
            .close_button(false)
            .title(
                div()
                    .track_focus(&heading)
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("merge-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(text("title")),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if confirm.is_focused(window) {
                    submitted.update(cx, |v, cx| v.submit(window, cx));
                    false
                } else {
                    close.is_focused(window) || cancel.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| closed.update(cx, |form, _| form.close()))
            .child(form.clone())
    });
    initial.focus(window, cx);
    state.update(cx, |form, cx| {
        let plan = cx.background_executor().spawn(async move {
            prepare_merge(
                &target.core,
                &target.workspace,
                &target.repo,
                (&current.0, &current.1),
                (&incoming.0, &incoming.1),
            )
        });
        form.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = plan.await;
            _ = this.update_in(cx, |form, _, cx| {
                form.preview_task = None;
                if form.open {
                    match result {
                        Ok(plan) => form.plan = Some(Arc::new(plan)),
                        Err(error) => form.error = Some(locale::app_error(&error)),
                    }
                    cx.notify();
                }
            });
        }));
    });
}

struct Form {
    owner: Entity<RepoView>,
    plan: Option<Arc<MergePlan>>,
    preview_task: Option<Task<()>>,
    error: Option<String>,
    name: String,
    current: String,
    options: Entity<SelectState<SearchableVec<&'static str>>>,
    no_ff: bool,
    open: bool,
    cancel: FocusHandle,
    confirm: FocusHandle,
}

impl Form {
    fn close(&mut self) {
        self.open = false;
        self.preview_task = None;
    }

    fn can_merge(&self, cx: &App) -> bool {
        let owner = self.owner.read(cx);
        self.open
            && self
                .plan
                .as_ref()
                .is_some_and(|plan| !plan.preview().up_to_date)
            && owner.working_copy_change_count() == 0
            && owner.can_save_stash(cx)
            && !owner.is_rebase_paused()
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_merge(cx) {
            return;
        }
        let Some(plan) = self.plan.clone() else {
            return;
        };
        let started = self.owner.update(cx, |owner, cx| {
            owner.merge_branch(plan, self.name.clone(), self.no_ff, cx)
        });
        if started {
            self.close();
            window.close_dialog(cx);
        }
    }

    fn preview_message(&self, cx: &App) -> (String, u32) {
        let Some(plan) = &self.plan else {
            return self.error.as_ref().map_or_else(
                || (text("checking").into(), crate::palette::text_muted()),
                |error| (error.clone(), 0xc8232e),
            );
        };
        let preview = plan.preview();
        let dirty = self.owner.read(cx).working_copy_change_count();
        if preview.up_to_date {
            return (text("upToDate").into(), crate::palette::text_muted());
        }
        if dirty > 0 {
            let key = if dirty == 1 {
                "dirtyWarning_one"
            } else {
                "dirtyWarning_other"
            };
            return (text(key).replace("{{count}}", &dirty.to_string()), 0xc8232e);
        }
        let count = preview.conflicts.len();
        if count == 0 {
            (text("noConflicts").into(), 0x197044)
        } else {
            let key = if count == 1 {
                "mayConflict_one"
            } else {
                "mayConflict_other"
            };
            (text(key).replace("{{count}}", &count.to_string()), 0xc8232e)
        }
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = |label, value: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(value))
        };
        let branch = |label: &str| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(crate::history::icon("git-branch", 13.))
                .child(div().min_w_0().truncate().child(label.to_owned()))
                .into_any_element()
        };
        let description = locale::branch_message(
            "merge.description",
            &[("name", &self.name), ("current", &self.current)],
        );
        let (message, color) = self.preview_message(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(description),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(12.))
                    .bg(rgb(crate::palette::canvas()))
                    .text_size(px(13.25))
                    .child(field(text("sourceLabel"), branch(&self.name)))
                    .child(field(text("targetLabel"), branch(&self.current)))
                    .child(field(
                        text("optionLabel"),
                        Select::new(&self.options)
                            .accessibility_label(text("optionAria"))
                            .w_full()
                            .h(px(36.))
                            .rounded(px(6.))
                            .bg(rgb(crate::palette::canvas()))
                            .text_size(px(13.))
                            .into_any_element(),
                    )),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(color))
                    .child(message),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt_3()
                    .child(
                        ui::button(
                            cx,
                            locale::branches("cancel"),
                            true,
                            cx.listener(|v, _, window, cx| {
                                v.close();
                                window.close_dialog(cx);
                            }),
                        )
                        .track_focus(&self.cancel)
                        .w(relative(0.31))
                        .flex_none(),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                text("confirm"),
                                self.can_merge(cx),
                                cx.listener(|v, _, window, cx| v.submit(window, cx)),
                            ),
                        )
                        .track_focus(&self.confirm)
                        .flex_1(),
                    ),
            )
    }
}
