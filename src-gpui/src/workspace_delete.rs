//! Confirm removal of a workspace and its catalog entries.
use crate::{Workbench, history::icon, locale, ui};
use gitwave_core::application::{AppContext, delete_workspace};
use gpui_kit::{component::WindowExt, prelude::*, *};
use std::cell::Cell;

pub(crate) fn open(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let view = owner.read(cx);
    let Some(index) = view.workspace.filter(|_| view.catalog.editable) else {
        return;
    };
    let workspace = &view.catalog.workspaces[index];
    let id = workspace.id.clone();
    let title =
        locale::commit_message("workspace", "deleteTitle").replace("{{name}}", &workspace.name);
    let core = view.catalog.context.clone();
    owner.update(cx, |owner, cx| owner.close_workspace_menu(window, cx));
    let confirmation = cx.new(|_| Confirmation {
        owner: owner.downgrade(),
        id,
        core,
        submitting: false,
        closed: false,
        error: None,
    });
    let focus = cx.focus_handle();
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        let pending = confirmation.read(cx).submitting;
        let cancel = confirmation.clone();
        let dismissed = confirmation.clone();
        let close = confirmation.clone();
        ui::dialog_surface(
            dialog
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| !cancel.read(cx).submitting)
                .on_close(move |_, _, cx| {
                    dismissed.update(cx, |confirmation, _| confirmation.closed = true)
                }),
            window,
            title.clone(),
            0.9,
            480.,
            confirmation.clone(),
        )
        .title(
            div()
                .id("delete-workspace-heading")
                .role(Role::Heading)
                .track_focus(&focus)
                .flex()
                .items_center()
                .justify_between()
                .child(title.clone())
                .child(
                    gpui_kit::base::Button::new("close-delete-workspace")
                        .disabled(pending)
                        .accessibility_label(locale::label("Close", "关闭"))
                        .size(px(24.))
                        .rounded_full()
                        .bg(rgb(0xdfdfdf))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("x", 14.))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |confirmation, cx| confirmation.cancel(window, cx));
                        }),
                ),
        )
    });
}

struct Confirmation {
    owner: WeakEntity<Workbench>,
    id: String,
    core: AppContext,
    submitting: bool,
    closed: bool,
    error: Option<String>,
}

impl Confirmation {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.submitting {
            return;
        }
        self.submitting = true;
        self.error = None;
        cx.notify();

        let core = self.core.clone();
        let id = self.id.clone();
        let target = id.clone();
        let owner = self.owner.clone();
        let operation = cx
            .background_executor()
            .spawn(async move { delete_workspace(&core, target) });
        cx.spawn_in(window, async move |confirmation, cx| {
            match operation.await {
                Ok(()) => {
                    _ = cx.update(|window, cx| {
                        _ = owner.update(cx, |owner, cx| owner.workspace_removed(&id, cx));
                        _ = confirmation
                            .update(cx, |confirmation, cx| confirmation.close(window, cx));
                    });
                }
                Err(error) => {
                    _ = confirmation.update_in(cx, |confirmation, _, cx| {
                        confirmation.submitting = false;
                        confirmation.error = Some(locale::app_error(&error));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.submitting {
            self.close(window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            window.close_dialog(cx);
        }
    }
}

impl Render for Confirmation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(locale::commit_message("workspace", "deleteDescription"))
            .when_some(self.error.as_ref(), |dialog, error| {
                dialog.child(
                    div()
                        .id("delete-workspace-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(error.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        ui::button(
                            locale::commit_message("action", "cancel"),
                            !self.submitting,
                            cx.listener(|dialog, _, window, cx| dialog.cancel(window, cx)),
                        )
                        .w(px(110.)),
                    )
                    .child(
                        ui::danger(ui::button(
                            locale::commit_message("action", "delete"),
                            !self.submitting,
                            cx.listener(|dialog, _, window, cx| dialog.submit(window, cx)),
                        ))
                        .flex_1(),
                    ),
            )
    }
}
