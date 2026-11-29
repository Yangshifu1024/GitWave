//! Shared session status bar for an idle workbench.
use crate::locale::label;
use gpui_kit::{
    component::{WindowExt, dialog::Dialog},
    prelude::*,
    *,
};

const HISTORY_HEADER: &str = "GitWaveOperationHistory";
actions!(operation_history, [FocusClose]);

#[cfg(feature = "desktop-replay")]
fn report_navigation(phase: &str, event: &KeystrokeEvent, window: &mut Window, cx: &mut App) {
    let key = event.keystroke.key.as_str();
    if matches!(key, "tab" | "enter" | "escape" | "space") {
        eprintln!(
            "replay navigation {phase} {key}: modifiers={:?}, preference={:?}, modal={}, focus={:?}, context={:?}, action={:?}",
            event.keystroke.modifiers,
            event.input_preference,
            window.has_active_dialog(cx),
            window.focused(cx),
            event.context_stack,
            event.action.as_ref().map(|action| action.name())
        );
    }
}

pub fn init(cx: &mut App) {
    #[cfg(feature = "desktop-replay")]
    {
        cx.intercept_keystrokes(|event, w, cx| report_navigation("before", event, w, cx))
            .detach();
        cx.observe_keystrokes(|event, w, cx| report_navigation("after", event, w, cx))
            .detach();
    }
    cx.bind_keys([
        KeyBinding::new("tab", FocusClose, Some(HISTORY_HEADER)),
        KeyBinding::new("shift-tab", FocusClose, Some(HISTORY_HEADER)),
    ]);
}

pub fn idle_footer(branch: Option<&str>) -> impl IntoElement + use<> {
    let status = SharedString::from(
        branch
            .unwrap_or_else(|| label("No repository selected", "未选择仓库"))
            .to_owned(),
    );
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
        .bg(rgb(0xececee))
        .border_t_1()
        .border_color(rgb(0xdbdbdd))
        .child(
            div()
                .id("sync-status")
                .role(Role::Status)
                .a11y_synthetic_children(|tree| {
                    tree.parent_node().set_live(accesskit::Live::Polite)
                })
                .aria_label(status.clone())
                .min_w_0()
                .max_w_full()
                .h(px(28.))
                .px_3()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .text_size(px(12.))
                .text_color(rgb(0x85858b))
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
                .hover(|d| d.bg(rgb(0xdfdfdf)))
                .child(log_title)
                .on_click(move |_, window, cx| {
                    let close_focus = cx.focus_handle();
                    let entry_focus = cx.focus_handle();
                    #[cfg(feature = "desktop-replay")]
                    eprintln!("replay history focus targets: header={entry_focus:?}, close={close_focus:?}");
                    let header_focus = entry_focus.clone();
                    window.open_dialog(cx, move |dialog, window, _| {
                        history_dialog(
                            dialog,
                            log_title,
                            &header_focus,
                            close_focus.clone(),
                            window,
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
) -> Dialog {
    let empty = label("No operations in this session.", "本次会话还没有操作。");
    let close = gpui_kit::base::DialogClose::new()
        .absolute()
        .right_0()
        .top_0()
        .trigger(|button| {
            button
                .track_focus(&close_focus)
                .size(px(24.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(0xdfdfdf))
                .hover(|d| d.bg(rgb(0xd2d2d4)))
                .child(
                    svg()
                        .path("icons/x.svg")
                        .size(px(14.))
                        .text_color(rgb(0x85858b)),
                )
        });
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
                .text_color(rgb(0x1b1b1d))
                .text_size(px(15.5))
                .line_height(px(24.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(close);
    dialog
        .centered()
        .width((window.viewport_size().width * 0.9).min(px(640.)))
        .min_h(px(104.))
        .rounded(px(12.))
        .bg(rgb(0xf4f4f5))
        .border_color(rgb(0xdbdbdd))
        .close_button(false)
        .button_props(
            gpui_kit::component::dialog::DialogButtonProps::default()
                .on_ok(move |_, window, _| close_focus.is_focused(window)),
        )
        .title(header)
        .child(
            div()
                .id("log-empty-message")
                .role(Role::Paragraph)
                .aria_label(empty)
                .mt(px(3.))
                .text_size(px(13.25))
                .line_height(px(20.))
                .text_color(rgb(0x85858b))
                .child(empty),
        )
}
