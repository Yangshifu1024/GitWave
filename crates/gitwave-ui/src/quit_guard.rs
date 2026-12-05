use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};

use gitwave_core::{
    application::{AppContext, DirtyRepoSummary, use_cases::summarize_dirty_repos},
    domain::workspace::Workspace,
};
use nsh_core::{
    element::{
        desktop::{cancel_quit_request, on_quit_request, quit},
        scroll,
    },
    prelude::*,
    t,
};

use crate::ui;

pub(crate) fn guard(
    close_request: Signal<u64>,
    context: Signal<Option<AppContext>>,
    workspaces: Signal<Vec<Workspace>>,
    active: Signal<Option<SharedString>>,
    git_busy: Signal<bool>,
    updates: crate::updater_feedback::Updates,
    notice: Signal<SharedString>,
) -> impl IntoElement {
    let owner = Owner::current();
    let checking = signal(false);
    let confirmation = signal_with(None::<Vec<DirtyRepoSummary>>, SignalEquals::Never);
    let installing = move || {
        if updates.installing() {
            notice.set(t!("updater.progress.quitBusy").into());
            true
        } else {
            false
        }
    };
    let request = move || {
        if checking.get_untracked() || confirmation.with_untracked(Option::is_some) {
            return;
        }
        if installing() {
            cancel_quit_request();
            return;
        }
        if git_busy.get_untracked() {
            notice.set(t!("quitGuard.busy").into());
            cancel_quit_request();
            return;
        }
        let target = active.get_untracked();
        let repos = workspaces.with_untracked(|workspaces| {
            let workspace = workspaces
                .iter()
                .find(|item| Some(item.id.as_str()) == target.as_deref())?;
            Some(workspace.repos.clone())
        });
        let Some((context, repos)) = context.get_untracked().zip(repos) else {
            quit();
            return;
        };
        checking.set(true);
        crate::ui::spawn_for(owner, async move {
            let mut scan =
                std::pin::pin!(blocking(move || summarize_dirty_repos(&context, &repos)));
            let mut deadline = std::pin::pin!(timer(Duration::from_millis(500)));
            let dirty = poll_fn(|cx| {
                if deadline.as_mut().poll(cx).is_ready() {
                    Poll::Ready(None)
                } else {
                    scan.as_mut().poll(cx).map(std::result::Result::ok)
                }
            })
            .await;
            checking.set(false);
            if active.get_untracked() != target || git_busy.get_untracked() || installing() {
                cancel_quit_request();
            } else if let Some(dirty) = dirty.filter(|repos| !repos.is_empty()) {
                confirmation.set(Some(dirty));
            } else {
                quit();
            }
        });
    };
    on_quit_request(request);
    effect(move || {
        if close_request.get() != 0 {
            untracked(request);
        }
    });
    let cancel = move || {
        confirmation.set(None);
        cancel_quit_request();
    };
    dynamic(move || {
        confirmation.get().map(|repos| {
            ui::dialog()
                .label(|| t!("quitGuard.title"))
                .on_cancel(cancel)
                .child(ui::dialog_body_with_backdrop(
                    view()
                        .p_4()
                        .gap_3()
                        .child(ui::dialog_heading(|| t!("quitGuard.title"), cancel))
                        .child(ui::dialog_description(|| t!("quitGuard.description")))
                        .child(
                            scroll()
                                .max_h(|| px(nsh_core::element::window().height.0 * 0.5))
                                .child(view().gap(px(6.0)).children(repos.into_iter().map(
                                    |repo| {
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .app_class("rounded-md bg-muted px-3 py-2")
                                            .child(
                                                text(repo.nickname.unwrap_or(repo.path))
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .truncate()
                                                    .select_text()
                                                    .app_class("text-sm"),
                                            )
                                            .child(
                                                text(move || {
                                                    t!(
                                                        "quitGuard.fileCount",
                                                        count = repo.file_count
                                                    )
                                                })
                                                .flex_none()
                                                .app_class("text-xs text-muted-foreground"),
                                            )
                                    },
                                ))),
                        )
                        .child(
                            ui::dialog_actions()
                                .child(ui::focus_dialog_button(
                                    ui::dialog_secondary()
                                        .child(text(|| t!("quitGuard.cancel")))
                                        .on_press(cancel),
                                ))
                                .child(
                                    ui::dialog_primary()
                                        .child(text(|| t!("quitGuard.confirm")))
                                        .on_press(move || {
                                            if installing() {
                                                cancel();
                                            } else if git_busy.get_untracked() {
                                                notice.set(t!("quitGuard.busy").into());
                                                cancel();
                                            } else {
                                                quit();
                                            }
                                        }),
                                ),
                        ),
                    480.0,
                    false,
                    cancel,
                ))
        })
    })
}
