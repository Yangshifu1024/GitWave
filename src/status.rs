//! Shared workbench status bar and operation history.
use crate::{
    history::Repository,
    locale::{label, sync},
};
use gitwave_core::infrastructure::git::remote::CancelFlag;
use gpui_kit::{
    component::{
        WindowExt,
        dialog::{Dialog, DialogButtonProps},
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use std::{collections::VecDeque, sync::atomic::Ordering, time::Duration};

const HISTORY_HEADER: &str = "GitWaveOperationHistory";
actions!(operation_history, [FocusClose]);

struct OperationEntry {
    id: usize,
    at: chrono::DateTime<chrono::Local>,
    target: String,
    label: String,
    operation: &'static str,
    outcome: &'static str,
}

#[derive(Default)]
struct OperationLog {
    next_id: usize,
    entries: VecDeque<OperationEntry>,
}

impl Global for OperationLog {}

#[derive(Default)]
struct Notice {
    generation: u64,
    message: Option<(SharedString, Rgba)>,
}

impl Global for Notice {}

#[derive(Default)]
enum SyncStatus {
    #[default]
    Idle,
    Running(SharedString, Option<CancelFlag>),
    QuietWrite,
    Credentials,
}

impl Global for SyncStatus {}

#[derive(Default)]
struct SyncOwners(Vec<AnyEntity>);

impl Global for SyncOwners {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    Fetch,
    Pull,
    Push,
}

impl SyncKind {
    pub fn operation(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Pull => "pull",
            Self::Push => "push",
        }
    }

    pub fn failure(self) -> &'static str {
        sync(match self {
            Self::Fetch => "fetchFailed",
            Self::Pull => "pullFailed",
            Self::Push => "pushFailed",
        })
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(OperationLog::default());
    cx.set_global(Notice::default());
    cx.set_global(SyncStatus::default());
    cx.set_global(SyncOwners::default());
    cx.bind_keys([
        KeyBinding::new("tab", FocusClose, Some(HISTORY_HEADER)),
        KeyBinding::new("shift-tab", FocusClose, Some(HISTORY_HEADER)),
    ]);
}

pub fn record(
    repo: &Repository,
    name: &str,
    operation: &'static str,
    succeeded: bool,
    cx: &mut App,
) {
    let outcome = if succeeded {
        label("Succeeded", "成功")
    } else {
        label("Failed", "失败")
    };
    record_outcome(repo, name, operation, outcome, cx);
}

pub fn record_cancelled(repo: &Repository, name: &str, operation: &'static str, cx: &mut App) {
    record_outcome(repo, name, operation, label("Cancelled", "已取消"), cx);
}

pub fn record_partial(repo: &Repository, name: &str, operation: &'static str, cx: &mut App) {
    record_outcome(
        repo,
        name,
        operation,
        label("Partially completed", "部分完成"),
        cx,
    );
}

fn record_outcome(
    repo: &Repository,
    name: &str,
    operation: &'static str,
    outcome: &'static str,
    cx: &mut App,
) {
    let log = cx.global_mut::<OperationLog>();
    log.next_id += 1;
    log.entries.push_front(OperationEntry {
        id: log.next_id,
        at: chrono::Local::now(),
        target: format!("{} / {}", repo.workspace, repo.repo),
        label: name.to_owned(),
        operation,
        outcome,
    });
    log.entries.truncate(200);
    cx.refresh_windows();
}

pub fn is_sync_busy(cx: &App) -> bool {
    !matches!(cx.global::<SyncStatus>(), SyncStatus::Idle)
}

pub fn begin_sync(progress: SharedString, cx: &mut App) -> Option<CancelFlag> {
    if is_sync_busy(cx) {
        return None;
    }
    let flag = CancelFlag::default();
    *cx.global_mut::<SyncStatus>() = SyncStatus::Running(progress, Some(flag.clone()));
    cx.refresh_windows();
    Some(flag)
}

pub fn begin_local_write(progress: &'static str, cx: &mut App) -> bool {
    begin_write(SyncStatus::Running(progress.into(), None), cx)
}

pub(crate) fn begin_quiet_write(cx: &mut App) -> bool {
    begin_write(SyncStatus::QuietWrite, cx)
}

fn begin_write(state: SyncStatus, cx: &mut App) -> bool {
    if is_sync_busy(cx) {
        return false;
    }
    *cx.global_mut::<SyncStatus>() = state;
    cx.refresh_windows();
    true
}

pub fn await_sync_credentials(cx: &mut App) {
    *cx.global_mut::<SyncStatus>() = SyncStatus::Credentials;
    cx.refresh_windows();
}

pub(crate) fn resume_sync(progress: SharedString, flag: CancelFlag, cx: &mut App) {
    *cx.global_mut::<SyncStatus>() = SyncStatus::Running(progress, Some(flag));
    cx.refresh_windows();
}

pub fn end_sync(cx: &mut App) {
    *cx.global_mut::<SyncStatus>() = SyncStatus::Idle;
    cx.global_mut::<SyncOwners>().0.clear();
    cx.refresh_windows();
}

pub(crate) fn retain_sync_owner(owner: AnyEntity, cx: &mut App) {
    if is_sync_busy(cx) {
        cx.global_mut::<SyncOwners>().0.push(owner);
    }
}

pub fn sync_info(text: impl Into<SharedString>, cx: &mut App) {
    show_notice(text, crate::palette::accent(), cx);
}

pub fn notice(text: impl Into<SharedString>, success: bool, cx: &mut App) {
    show_notice(text, if success { 0x22834c } else { 0xc53e51 }, cx);
}

pub fn inform(text: impl Into<SharedString>, cx: &mut App) {
    show_notice(text, 0x535359, cx);
}

fn show_notice(text: impl Into<SharedString>, color: u32, cx: &mut App) {
    let notice = cx.global_mut::<Notice>();
    notice.generation += 1;
    notice.message = Some((text.into(), rgb(color)));
    let generation = notice.generation;
    cx.refresh_windows();
    let timer = cx.background_executor().timer(Duration::from_secs(15));
    cx.spawn(async move |cx| {
        timer.await;
        cx.update(|cx| {
            let notice = cx.global_mut::<Notice>();
            if notice.generation == generation {
                notice.message = None;
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

pub fn footer(branch: Option<&str>, cx: &App) -> impl IntoElement + use<> {
    let notice = cx.global::<Notice>().message.clone();
    let (running, cancel) = match cx.global::<SyncStatus>() {
        SyncStatus::Running(progress, flag) => (
            Some(progress.clone()),
            flag.as_ref()
                .filter(|flag| !flag.load(Ordering::Relaxed))
                .map(|flag| (progress.clone(), flag.clone())),
        ),
        _ => (None, None),
    };
    let (status, color) = if let Some(ref progress) = running {
        (progress.clone(), rgb(crate::palette::accent()))
    } else {
        notice.clone().unwrap_or_else(|| {
            (
                SharedString::from(
                    branch
                        .unwrap_or_else(|| label("No repository selected", "未选择仓库"))
                        .to_owned(),
                ),
                rgb(crate::palette::text_muted()),
            )
        })
    };
    let log_title = label("Operation history", "操作记录");
    div()
        .id("workbench-status-bar")
        .role(Role::ContentInfo)
        .min_w_0()
        .flex_none()
        .h(px(32.))
        .px_2()
        .flex()
        .items_center()
        .bg(rgb(crate::palette::canvas()))
        .border_t_1()
        .border_color(rgb(crate::palette::border()))
        .child(
            div()
                .id("sync-status")
                .role(Role::Status)
                .a11y_synthetic_children(|tree| {
                    tree.parent_node().set_live(accesskit::Live::Polite)
                })
                .aria_label(status.clone())
                .relative()
                .min_w_0()
                .max_w_full()
                .h(px(28.))
                .px_3()
                .when(cancel.is_some(), |bar| bar.pr(px(32.)))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .text_size(px(12.))
                .text_color(color)
                .when(running.is_none() && notice.is_some(), |bar| {
                    bar.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(color),
                    )
                })
                .when_some(running, |bar, progress| {
                    bar.child(
                        div()
                            .id("remote-sync-progress")
                            .role(Role::ProgressIndicator)
                            .aria_label(progress.clone())
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .overflow_hidden()
                            .bg(color.opacity(0.25))
                            .child(
                                div()
                                    .absolute()
                                    .h_full()
                                    .w(relative(0.4))
                                    .bg(color)
                                    .with_animation(
                                        "remote-sync-progress-sweep",
                                        Animation::new(Duration::from_millis(1500)).repeat(),
                                        |fill, phase| fill.left(relative(1.4 * phase - 0.4)),
                                    ),
                            ),
                    )
                })
                .when_some(cancel, |bar, (progress, flag)| {
                    bar.child(
                        gpui_kit::base::Button::new("cancel-remote-sync")
                            .accessibility_label(format!(
                                "{} — {}",
                                progress,
                                label("cancel", "取消")
                            ))
                            .absolute()
                            .right_1()
                            .top(px(4.))
                            .size(px(20.))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(rgb(crate::palette::text_muted()))
                            .hover(|button| {
                                button
                                    .bg(rgb(0xc53e51).opacity(0.1))
                                    .text_color(rgb(0xc53e51))
                            })
                            .child(
                                svg()
                                    .path("icons/x.svg")
                                    .size(px(12.))
                                    .text_color(rgb(crate::palette::text_muted())),
                            )
                            .on_click(move |_, _, cx| {
                                flag.store(true, Ordering::Relaxed);
                                cx.refresh_windows();
                            }),
                    )
                })
                .child(div().min_w_0().truncate().child(status)),
        )
        .child(
            gpui_kit::base::Button::new("operation-history")
                .accessibility_label(log_title)
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .flex_none()
                .h(px(28.))
                .px_2()
                .flex()
                .items_center()
                .rounded(px(6.))
                .hover(|d| d.bg(rgb(crate::palette::secondary())))
                .child(log_title)
                .on_click(move |_, window, cx| {
                    if window.has_active_dialog(cx) {
                        return;
                    }
                    let close_focus = cx.focus_handle();
                    let entry_focus = cx.focus_handle();
                    let header_focus = entry_focus.clone();
                    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
                        history_dialog(
                            dialog,
                            log_title,
                            &header_focus,
                            close_focus.clone(),
                            window,
                            cx,
                            &cx.global::<OperationLog>().entries,
                        )
                    });
                    entry_focus.focus(window, cx);
                }),
        )
}

fn history_dialog(
    dialog: Dialog,
    title: &'static str,
    header_focus: &FocusHandle,
    close_focus: FocusHandle,
    window: &Window,
    cx: &App,
    entries: &VecDeque<OperationEntry>,
) -> Dialog {
    let empty = label("No operations in this session.", "本次会话还没有操作。");
    let tab_target = close_focus.clone();
    let header = div()
        .id("operation-history-header")
        .role(Role::Group)
        .aria_label(title)
        .track_focus(header_focus)
        .key_context(HISTORY_HEADER)
        .on_action(move |_: &FocusClose, window, cx| tab_target.focus(window, cx))
        .relative()
        .h(px(24.))
        .child(
            div()
                .id("log-title")
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(title)
                .mr(px(40.))
                .text_color(rgb(crate::palette::text_primary()))
                .text_size(px(15.5))
                .line_height(px(24.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(crate::ui::dialog_close(cx, &close_focus));
    dialog
        .centered()
        .width((window.viewport_size().width * 0.9).min(px(640.)))
        .min_h(px(104.))
        .rounded(px(12.))
        .bg(rgb(crate::palette::elevated()))
        .border_color(rgb(crate::palette::border()))
        .close_button(false)
        .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
            if close_focus.is_focused(window) {
                // Restore focus to the footer while the dialog fades out, as Esc does.
                window.close_dialog(cx);
            }
            false
        }))
        .title(header)
        .when(entries.is_empty(), |d| {
            d.child(
                div()
                    .id("log-empty-message")
                    .role(Role::Paragraph)
                    .aria_label(empty)
                    .mt(px(3.))
                    .text_size(px(13.25))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(empty),
            )
        })
        .when(!entries.is_empty(), |d| {
            d.child(
                div()
                    .id("operation-entries")
                    .role(Role::List)
                    .max_h(window.viewport_size().height * 0.55)
                    .overflow_y_scroll()
                    .children(entries.iter().map(|entry| {
                        let target = entry.target.clone();
                        div()
                            .id(entry.id)
                            .role(Role::ListItem)
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .py_1()
                            .text_size(px(12.))
                            .child(
                                entry
                                    .at
                                    .format(label("%-I:%M:%S %p", "%H:%M:%S"))
                                    .to_string(),
                            )
                            .child(
                                div()
                                    .id("operation-repository")
                                    .tooltip(move |w, cx| Tooltip::new(target.clone()).build(w, cx))
                                    .child(entry.label.clone()),
                            )
                            .child(div().font_weight(FontWeight::BOLD).child(entry.operation))
                            .child(entry.outcome)
                    })),
            )
        })
}
