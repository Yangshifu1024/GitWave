//! Confirm the source commit shown by either History entry point.
use std::sync::Arc;

use gitwave_core::{
    application::branch_checkout::commit_rewrite::CommitRewritePlan,
    domain::error_codes::git::CHERRY_PICK_TARGET_CHANGED,
};
use gpui_kit::{
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};

use crate::{locale, repository::RepoView, ui};

pub(crate) fn open(
    owner: Entity<RepoView>,
    plan: CommitRewritePlan,
    short: String,
    subject: String,
    close_on_error: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let title = locale::commit_message("cherryPick", "confirmTitle").replace("{{sha}}", &short);
    let description: SharedString = locale::commit_message("cherryPick", "confirmDescription")
        .replace("{{subject}}", &subject)
        .into();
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
            close_on_error,
            open: true,
            writing: false,
            cancel,
            confirm,
        }
    });
    window.open_dialog(cx, move |dialog, window, _| {
        let enter = form.clone();
        let cancel = form.clone();
        let dismissed = form.clone();
        let close_key = close.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .bg(rgb(0xf4f4f5))
            .border_color(rgb(0xdbdbdd))
            .rounded(px(12.))
            .close_button(false)
            .title(
                div()
                    .id("cherry-pick-heading")
                    .role(Role::Group)
                    .aria_label(title.clone())
                    .aria_description(description.clone())
                    .track_focus(&heading)
                    .relative()
                    .min_h(px(24.))
                    .child(
                        div()
                            .id("cherry-pick-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .pr_8()
                            .whitespace_normal()
                            .child(title.clone()),
                    )
                    .child(ui::dialog_close(&close)),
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
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(0x535359))
                            .child(description.clone()),
                    )
                    .child(form.clone()),
            )
    });
    initial.focus(window, cx);
}

struct Form {
    owner: Entity<RepoView>,
    plan: Arc<CommitRewritePlan>,
    short: String,
    close_on_error: bool,
    open: bool,
    writing: bool,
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
            owner.start_history_cherry_pick(self.plan.clone(), cx)
        }) else {
            return;
        };
        self.writing = true;
        cx.notify();
        let short = self.short.clone();
        cx.spawn_in(window, async move |form, cx| {
            let result = task.await;
            _ = form.update_in(cx, |form, window, cx| {
                form.writing = false;
                if form.close_on_error
                    || result.is_ok()
                    || result
                        .as_ref()
                        .is_err_and(|error| error.code() == CHERRY_PICK_TARGET_CHANGED)
                {
                    form.dismiss(window, cx);
                }
                cx.notify();
            });
            _ = cx.update(|_, cx| {
                owner.update(cx, |owner, cx| {
                    owner.finish_history_cherry_pick(&result, &short, cx)
                })
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cancel = ui::button(
            locale::commit_message("action", "cancel"),
            true,
            cx.listener(|form, _, window, cx| form.dismiss(window, cx)),
        )
        .track_focus(&self.cancel)
        .hover(|button| button.bg(rgb(0xe8e8e8)))
        .min_w_0()
        .flex_basis(px(18.))
        .flex_grow(3.);
        let confirm = ui::primary(ui::button(
            locale::commit_message("action", "cherryPick"),
            !self.writing,
            cx.listener(|form, _, window, cx| form.submit(window, cx)),
        ))
        .hover(|button| button.bg(rgb(0x3592f9)))
        .active(|button| button.bg(rgb(0x3592f9)))
        .track_focus(&self.confirm)
        .min_w_0()
        .flex_basis(px(18.))
        .flex_grow(7.);
        div().flex().gap_2().child(cancel).child(confirm)
    }
}
