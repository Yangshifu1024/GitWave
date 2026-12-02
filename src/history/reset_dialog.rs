//! Confirmation for resetting the current branch to the chosen History row.
use std::sync::Arc;

use gitwave_core::{
    application::branch_checkout::reset::ResetPlan, domain::error_codes::git::RESET_TARGET_CHANGED,
};
use gpui_kit::{
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};

use crate::{locale, repository::RepoView, ui};

pub(crate) fn open(owner: Entity<RepoView>, plan: ResetPlan, window: &mut Window, cx: &mut App) {
    let short = plan.target().to_string()[..7].to_owned();
    let title = locale::interpolate(locale::reflog("resetTitle"), |key| match key {
        "name" => Some(plan.branch()),
        "oid" => Some(short.as_str()),
        _ => None,
    });
    let focus: [FocusHandle; 4] = std::array::from_fn(|_| cx.focus_handle());
    let [heading, close, cancel, confirm] = focus.clone();
    let initial = heading.clone();
    let form = cx.new(|cx| {
        cx.observe_in(&owner, window, move |form: &mut Form, owner, window, cx| {
            if form.open && !owner.read(cx).shows_history() {
                let switched = window.focused(cx).filter(|handle| !focus.contains(handle));
                form.dismiss(window, cx);
                if let Some(handle) = switched {
                    handle.focus(window, cx);
                }
            }
        })
        .detach();
        Form {
            owner,
            plan: Arc::new(plan),
            short,
            open: true,
            writing: false,
            error: None,
            cancel,
            confirm,
        }
    });
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let enter = form.clone();
        let cancel = form.clone();
        let dismissed = form.clone();
        let close_key = close.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .bg(rgb(crate::palette::elevated()))
            .border_color(rgb(crate::palette::border()))
            .rounded(px(12.))
            .close_button(false)
            .title(
                div()
                    .id("reset-commit-heading")
                    .role(Role::Group)
                    .aria_label(title.clone())
                    .aria_description(locale::reflog("resetDescription"))
                    .track_focus(&heading)
                    .relative()
                    .min_h(px(24.))
                    .child(
                        div()
                            .id("reset-commit-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .pr_8()
                            .whitespace_normal()
                            .child(title.clone()),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(
                DialogButtonProps::default()
                    .on_ok(move |_, window, cx| {
                        enter.update(cx, |form, cx| {
                            if close_key.is_focused(window) || form.cancel.is_focused(window) {
                                form.dismiss(window, cx);
                            } else if form.confirm.is_focused(window) {
                                form.submit(window, cx);
                            }
                        });
                        false
                    })
                    .on_cancel(move |_, window, cx| {
                        cancel.update(cx, |form, cx| form.dismiss(window, cx));
                        false
                    }),
            )
            .on_close(move |_, _, cx| dismissed.update(cx, |form, _| form.open = false))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(35.))
                    .child(
                        div()
                            .pt(px(3.))
                            .pr(px(40.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(locale::reflog("resetDescription")),
                    )
                    .child(form.clone()),
            )
    });
    initial.focus(window, cx);
}

struct Form {
    owner: Entity<RepoView>,
    plan: Arc<ResetPlan>,
    short: String,
    open: bool,
    writing: bool,
    error: Option<String>,
    cancel: FocusHandle,
    confirm: FocusHandle,
}

impl Form {
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.open, false) {
            window.close_dialog(cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || self.writing {
            return;
        }
        let owner = self.owner.clone();
        let Some(task) = owner.update(cx, |owner, cx| {
            owner.start_history_reset(self.plan.clone(), cx)
        }) else {
            return;
        };
        self.writing = true;
        self.error = None;
        cx.notify();
        let short = self.short.clone();
        cx.spawn_in(window, async move |form, cx| {
            let result = task.await;
            _ = form.update_in(cx, |form, window, cx| {
                form.writing = false;
                match &result {
                    Ok(_) => form.dismiss(window, cx),
                    Err(error) if error.code() == RESET_TARGET_CHANGED => form.dismiss(window, cx),
                    Err(error) => form.error = Some(locale::app_error(error)),
                }
                cx.notify();
            });
            _ = cx.update(|_, cx| {
                owner.update(cx, |owner, cx| {
                    owner.finish_history_reset(&result, &short, cx)
                })
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cancel = ui::button(
            cx,
            locale::commit_message("action", "cancel"),
            true,
            cx.listener(|form, _, window, cx| form.dismiss(window, cx)),
        )
        .track_focus(&self.cancel)
        .bg(rgb(crate::palette::secondary()))
        .hover(|button| button.bg(rgb(crate::palette::elevated())))
        .flex_basis(px(139.));
        let confirm = ui::danger(
            cx,
            ui::button(
                cx,
                locale::reflog("resetConfirm"),
                !self.writing,
                cx.listener(|form, _, window, cx| form.submit(window, cx)),
            ),
        )
        .track_focus(&self.confirm)
        .flex_1();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when_some(self.error.clone(), |area, error| {
                area.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0xff383c))
                        .child(error),
                )
            })
            .child(div().flex().gap_2().child(cancel).child(confirm))
    }
}
