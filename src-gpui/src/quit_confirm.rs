//! Confirm before quitting a workspace that contains uncommitted files.
use crate::{Workbench, locale, ui};
use gitwave_core::application::{DirtyRepoSummary, use_cases::summarize_dirty_repos};
use gpui_kit::{
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariants},
    },
    prelude::*,
    *,
};
use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};

actions!(quit_confirm, [Request]);

pub(crate) fn defer_request(owner: WeakEntity<Workbench>, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        if let Some(owner) = owner.upgrade() {
            request(&owner, window, cx);
        }
    });
}

pub(crate) fn request(owner: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    owner.update(cx, |view, cx| {
        // Other forms may close the top dialog after an asynchronous write.
        // Keep the quit prompt out of that stack until the form has closed.
        if view.quit_checking || window.has_active_dialog(cx) {
            return;
        }
        let Some(workspace) = view.workspace.map(|index| &view.catalog.workspaces[index]) else {
            cx.quit();
            return;
        };

        let repos = workspace.repos.clone();
        let context = view.catalog.context.clone();
        view.quit_checking = true;
        let executor = cx.background_executor();
        let deadline = executor.timer(Duration::from_millis(500));
        // Keep the timer and status task in the same foreground future so a
        // late scan cannot open a prompt after the deadline has allowed quit.
        let status = executor.spawn(async move { summarize_dirty_repos(&context, &repos) });
        cx.spawn_in(window, async move |owner, cx| {
            let mut status = std::pin::pin!(status);
            let mut deadline = std::pin::pin!(deadline);
            let dirty = poll_fn(|cx| {
                if deadline.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(None);
                }
                status.as_mut().poll(cx).map(Some)
            })
            .await;
            _ = owner.update_in(cx, |view, window, cx| {
                view.quit_checking = false;
                if window.has_active_dialog(cx) {
                    return;
                }
                if let Some(dirty) = dirty.filter(|repos| !repos.is_empty()) {
                    show(dirty, window, cx);
                } else {
                    cx.quit();
                }
            });
        })
        .detach();
    });
}

fn show(repos: Vec<DirtyRepoSummary>, window: &mut Window, cx: &mut App) {
    let cancel = cx.focus_handle();
    let confirm = cx.focus_handle();
    let initial = cancel.clone();
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let cancel_key = cancel.clone();
        let confirm_key = confirm.clone();
        ui::dialog_surface(
            cx,
            dialog
                .overlay_closable(true)
                .on_ok(move |_, window, cx| {
                    if confirm_key.is_focused(window) {
                        cx.quit();
                    }
                    cancel_key.is_focused(window)
                })
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("cancel-quit")
                                .small()
                                .track_focus(&cancel)
                                .label(locale::quit_guard("cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm-quit")
                                .small()
                                .primary()
                                .track_focus(&confirm)
                                .label(locale::quit_guard("confirm"))
                                .on_click(|_, _, cx| cx.quit()),
                        ),
                ),
            window,
            locale::quit_guard("title"),
            0.9,
            480.,
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(crate::palette::text_secondary()))
                        .child(locale::quit_guard("description")),
                )
                .child(
                    div()
                        .id("quit-dirty-repositories")
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .max_h(window.viewport_size().height * 0.5)
                        .overflow_y_scroll()
                        .children(repos.iter().map(|repo| {
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .rounded_md()
                                .bg(rgb(crate::palette::canvas()))
                                .px_3()
                                .py_2()
                                .child(div().min_w_0().truncate().text_sm().child(
                                    repo.nickname.clone().unwrap_or_else(|| repo.path.clone()),
                                ))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(rgb(crate::palette::text_muted()))
                                        .child(
                                            locale::quit_guard("fileCount")
                                                .replace("{{count}}", &repo.file_count.to_string()),
                                        ),
                                )
                        })),
                ),
        )
    });
    initial.focus(window, cx);
}
