//! Confirm the source commit shown by either History entry point.
use std::sync::Arc;

use gitwave_core::{
    application::branch_checkout::commit_rewrite::{
        CommitRewritePlan, prepare_cherry_pick, prepare_revert,
    },
    domain::{
        error::Result,
        error_codes::git::{CHERRY_PICK_TARGET_CHANGED, REVERT_TARGET_CHANGED},
    },
};
use gpui_kit::{
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};

use crate::{locale, repository::RepoView, ui};

use super::Repository;

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    CherryPick,
    Revert,
}

impl Operation {
    pub(crate) fn prepare(self, target: &Repository, oid: &str) -> Result<CommitRewritePlan> {
        let prepare = match self {
            Self::CherryPick => prepare_cherry_pick,
            Self::Revert => prepare_revert,
        };
        prepare(&target.core, &target.workspace, &target.repo, oid)
    }

    fn key(self) -> &'static str {
        match self {
            Self::CherryPick => "cherryPick",
            Self::Revert => "revert",
        }
    }

    fn stale_code(self) -> &'static str {
        match self {
            Self::CherryPick => CHERRY_PICK_TARGET_CHANGED,
            Self::Revert => REVERT_TARGET_CHANGED,
        }
    }
}

pub(crate) struct Confirmation {
    pub operation: Operation,
    pub short: String,
    pub subject: String,
    pub close_on_error: bool,
}

pub(crate) fn open(
    owner: Entity<RepoView>,
    plan: CommitRewritePlan,
    confirmation: Confirmation,
    window: &mut Window,
    cx: &mut App,
) {
    let Confirmation {
        operation,
        short,
        subject,
        close_on_error,
    } = confirmation;
    let title = locale::commit_message(operation.key(), "confirmTitle").replace("{{sha}}", &short);
    let description: SharedString = locale::commit_message(operation.key(), "confirmDescription")
        .replace("{{subject}}", &subject)
        .into();
    let success = locale::commit_message(operation.key(), "done").replace("{{sha}}", &short);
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
            operation,
            success,
            close_on_error,
            open: true,
            writing: false,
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
                    .id("commit-rewrite-heading")
                    .role(Role::Group)
                    .aria_label(title.clone())
                    .aria_description(description.clone())
                    .track_focus(&heading)
                    .relative()
                    .min_h(px(24.))
                    .child(
                        div()
                            .id("commit-rewrite-title")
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
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(crate::palette::text_secondary()))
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
    operation: Operation,
    success: String,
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
            owner.start_history_rewrite(self.plan.clone(), cx)
        }) else {
            return;
        };
        self.writing = true;
        cx.notify();
        let success = self.success.clone();
        cx.spawn_in(window, async move |form, cx| {
            let result = task.await;
            _ = form.update_in(cx, |form, window, cx| {
                form.writing = false;
                if form.close_on_error
                    || result.is_ok()
                    || result
                        .as_ref()
                        .is_err_and(|error| error.code() == form.operation.stale_code())
                {
                    form.dismiss(window, cx);
                }
                cx.notify();
            });
            _ = cx.update(|_, cx| {
                owner.update(cx, |owner, cx| {
                    owner.finish_history_rewrite(&result, success, cx)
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
        .min_w_0()
        .flex_basis(px(18.))
        .flex_grow(3.);
        let confirm = ui::button(
            cx,
            locale::commit_message("action", self.operation.key()),
            !self.writing,
            cx.listener(|form, _, window, cx| form.submit(window, cx)),
        );
        let confirm = match self.operation {
            // `ui::primary` already hovers with the palette accent.
            // The fixed blue stayed #3592f9 under Tide.
            Operation::CherryPick => ui::primary(cx, confirm),
            Operation::Revert => ui::danger(cx, confirm),
        }
        .track_focus(&self.confirm)
        .min_w_0()
        .flex_basis(px(18.))
        .flex_grow(7.);
        div().flex().gap_2().child(cancel).child(confirm)
    }
}
