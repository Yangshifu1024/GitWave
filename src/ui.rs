//! Shared workbench controls used in native dialogs and revision tools.
use gpui_kit::{
    base::{Button, Scrollbar, ScrollbarHandle, ScrollbarMode},
    component::{
        ActiveTheme as _, WindowExt,
        dialog::{Dialog, DialogButtonProps, DialogEntrance},
    },
    prelude::*,
    *,
};

const LOOKUP_DIALOG: &str = "GitWaveLookup";

/// Open an application dialog with the workbench's common fade transition.
pub(crate) fn open_dialog(
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) {
    window.open_dialog(cx, move |dialog, window, cx| {
        build(dialog, window, cx).entrance(DialogEntrance::Fade)
    });
}

pub(crate) fn vertical_scrollbar(
    cx: &App,
    id: &'static str,
    handle: &(impl ScrollbarHandle + Clone),
) -> Div {
    let thumb = cx.theme().scrollbar_thumb;
    let hover = cx.theme().scrollbar_thumb_hover;
    div().absolute().inset_0().child(
        Scrollbar::vertical(handle)
            .id(id)
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(move |styles| {
                styles
                    .track(|track| track.width(px(10.)))
                    .thumb(|thumb_style| thumb_style.width(px(6.)).radius(px(3.)).bg(thumb))
                    .thumb_hover(move |thumb_style| thumb_style.bg(hover))
            }),
    )
}

pub fn copy_and_report(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    let clipboard = cx.read_from_clipboard_async();
    cx.spawn(async move |cx| {
        let copied = clipboard
            .await
            .ok()
            .flatten()
            .and_then(|item| item.text())
            .as_deref()
            == Some(text.as_str());
        let message = if copied {
            crate::locale::commit_message("menu", "copied")
        } else {
            crate::locale::commit_message("explain", "clipboardUnavailable")
        };
        cx.update(|cx| crate::status::notice(message, copied, cx));
    })
    .detach();
}

pub fn init(cx: &mut App) {
    // Lookup dialogs have no default submit. Enter belongs to the focused control.
    cx.bind_keys([KeyBinding::new(
        "enter",
        Unbind("ui::Confirm".into()),
        Some(LOOKUP_DIALOG),
    )]);
}

pub fn workbench_header(layout: &Entity<crate::split::Layout>, cx: &App) -> Div {
    let hidden = layout.read(cx).sidebar_hidden;
    let layout = layout.clone();
    let label = if crate::commit_header::chinese_ui() {
        "显示或隐藏导航"
    } else {
        "Toggle navigator"
    };
    let surface = cx.theme().popover;
    let border = cx.theme().border;
    let hover = cx.theme().secondary;
    let focus = cx.theme().ring;
    div()
        .flex_none()
        .h(px(40.))
        .px_2()
        .gap_2()
        .flex()
        .items_center()
        .bg(surface)
        .border_b_1()
        .border_color(border)
        .child(
            gpui_kit::base::Button::new("toggle-sidebar")
                .h(px(28.))
                .w(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .accessibility_label(label)
                .aria_toggled(if hidden {
                    Toggled::False
                } else {
                    Toggled::True
                })
                .hover(move |d| d.bg(hover))
                .focus_visible(move |d| d.border_1().border_color(focus))
                .child(
                    svg()
                        .path(format!(
                            "icons/{}.svg",
                            if hidden {
                                "panel-left-open"
                            } else {
                                "panel-left-close"
                            }
                        ))
                        .size(px(16.))
                        // Ghost buttons use primary ink. The shared icon
                        // helper keeps painting secondary for other callers.
                        .text_color(rgb(crate::palette::text_primary())),
                )
                .on_click(move |_, _, cx| {
                    layout.update(cx, |l, cx| {
                        l.sidebar_hidden = !l.sidebar_hidden;
                        cx.notify();
                    })
                }),
        )
}

pub fn button(
    cx: &App,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    let label = label.into();
    let border = cx.theme().input;
    let hover = cx.theme().secondary;
    let focus = cx.theme().ring;
    gpui_kit::base::Button::new(label.clone())
        .disabled(!enabled)
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .hover(move |d| d.bg(hover))
        .focus_visible(move |d| d.border_color(focus))
        .when(!enabled, |d| d.opacity(0.45))
        .accessibility_label(label.clone())
        .child(label)
        .on_click(on_click)
}

pub fn primary(cx: &App, button: gpui_kit::base::Button) -> gpui_kit::base::Button {
    let hover = cx.theme().primary_hover;
    button
        .bg(cx.theme().primary)
        .border_color(transparent_black())
        .text_color(cx.theme().primary_foreground)
        .hover(move |d| d.bg(hover))
}

pub fn danger(cx: &App, button: gpui_kit::base::Button) -> gpui_kit::base::Button {
    let hover = cx.theme().danger_hover;
    button
        .bg(cx.theme().danger)
        .border_color(transparent_black())
        .text_color(cx.theme().danger_foreground)
        .hover(move |d| d.bg(hover))
        .active(move |d| d.bg(hover))
}

pub fn checkbox(
    cx: &App,
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Checkbox {
    let label = label.into();
    checkbox_control(cx, id, label.clone(), checked, on_change).child(label)
}

pub fn checkbox_control(
    cx: &App,
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Checkbox {
    use gpui_kit::base::{Checkbox, CheckboxState};

    Checkbox::new(id)
        .accessibility_label(label.into())
        .checked(checked)
        .flex()
        .items_center()
        .gap_2()
        .h(px(20.))
        .text_size(px(13.25))
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(if checked {
                    cx.theme().primary
                } else {
                    cx.theme().input
                })
                .bg(if checked {
                    cx.theme().primary
                } else {
                    cx.theme().popover
                })
                .when(checked, |mark| {
                    mark.child(
                        svg()
                            .path("icons/check.svg")
                            .size(px(12.))
                            .text_color(white()),
                    )
                }),
        )
        .on_change(move |state, _, window, cx| {
            on_change(&(state == CheckboxState::Checked), window, cx)
        })
}

pub fn dialog_close(cx: &App, focus: &FocusHandle) -> impl IntoElement + use<> {
    let rest = cx.theme().secondary;
    let hover = cx.theme().popover;
    let icon = cx.theme().muted_foreground;
    gpui_kit::base::DialogClose::new()
        .absolute()
        .right_0()
        .top_0()
        .trigger(move |button| {
            button
                .track_focus(focus)
                .size(px(24.))
                .cursor_pointer()
                .rounded_full()
                .bg(rest)
                .hover(move |d| d.bg(hover))
                .child(svg().path("icons/x.svg").size(px(14.)).text_color(icon))
        })
}

pub fn show_error(message: String, window: &mut Window, cx: &mut App) {
    let focus = std::array::from_fn(|_| cx.focus_handle());
    open_alert(None, message, "OK", None, focus, window, cx);
}

struct ErrorDialog {
    closed: bool,
}

pub fn show_scoped_error<T: 'static>(
    message: String,
    owner: &Entity<T>,
    active: fn(&T) -> bool,
    window: &mut Window,
    cx: &mut App,
) {
    show_scoped_alert(None, message, "OK", owner, active, window, cx);
}

pub fn show_scoped_alert<T: 'static>(
    title: Option<String>,
    message: String,
    button_label: &'static str,
    owner: &Entity<T>,
    active: fn(&T) -> bool,
    window: &mut Window,
    cx: &mut App,
) {
    let focus: [FocusHandle; 3] = std::array::from_fn(|_| cx.focus_handle());
    let modal_focus = focus.clone();
    let dialog = cx.new(|cx| {
        cx.observe_in(
            owner,
            window,
            move |view: &mut ErrorDialog, owner, window, cx| {
                if !view.closed && !active(owner.read(cx)) {
                    view.closed = true;
                    let switched_focus = window
                        .focused(cx)
                        .filter(|handle| !modal_focus.contains(handle));
                    window.close_dialog(cx);
                    if let Some(handle) = switched_focus {
                        handle.focus(window, cx);
                    }
                }
            },
        )
        .detach();
        ErrorDialog { closed: false }
    });
    open_alert(
        title,
        message,
        button_label,
        Some(dialog),
        focus,
        window,
        cx,
    );
}

fn open_alert(
    title: Option<String>,
    message: String,
    button_label: &'static str,
    owner: Option<Entity<ErrorDialog>>,
    [header_focus, close_focus, ok_focus]: [FocusHandle; 3],
    window: &mut Window,
    cx: &mut App,
) {
    let initial = header_focus.clone();
    let fill_footer = title.is_some();
    let title = title.unwrap_or_else(|| "Error".into());
    open_dialog(window, cx, move |dialog, window, cx| {
        let close = close_focus.clone();
        let ok = ok_focus.clone();
        let owner = owner.clone();
        let enter_owner = owner.clone();
        let cancel_owner = owner.clone();
        let footer_owner = owner.clone();
        let heading = div()
            .id("write-error-header")
            .role(Role::Group)
            .aria_label(title.clone())
            .track_focus(&header_focus)
            .relative()
            .h(px(24.))
            .child(
                div()
                    .id("write-error-title")
                    .role(Role::Heading)
                    .aria_level(2)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(15.5))
                    .line_height(px(24.))
                    .pr_8()
                    .truncate()
                    .child(title.clone()),
            )
            .child(dialog_close(cx, &close_focus));
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .bg(cx.theme().popover)
            .rounded(px(12.))
            .border_color(cx.theme().border)
            .close_button(false)
            .title(heading)
            .on_close(move |_, _, cx| {
                if let Some(owner) = &owner {
                    owner.update(cx, |dialog, _| dialog.closed = true);
                }
            })
            .button_props(
                DialogButtonProps::default()
                    .on_ok(move |_, window, cx| {
                        if close.is_focused(window) || ok.is_focused(window) {
                            dismiss_alert(enter_owner.as_ref(), window, cx);
                        }
                        false
                    })
                    .on_cancel(move |_, window, cx| {
                        dismiss_alert(cancel_owner.as_ref(), window, cx);
                        false
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(if fill_footer { 35. } else { 12. }))
                    .child(
                        div()
                            .when(fill_footer, |description| description.pt(px(3.)))
                            .pr(px(40.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(0x535359))
                            .child(message.clone()),
                    )
                    .child(
                        div().flex().justify_end().child(primary(
                            cx,
                            button(cx, button_label, true, move |_, window, cx| {
                                dismiss_alert(footer_owner.as_ref(), window, cx);
                            })
                            .when(fill_footer, |button| button.w_full())
                            .track_focus(&ok_focus),
                        )),
                    ),
            )
    });
    initial.focus(window, cx);
}

fn dismiss_alert(owner: Option<&Entity<ErrorDialog>>, window: &mut Window, cx: &mut App) {
    if owner.is_none_or(|owner| {
        owner.update(cx, |dialog, _| !std::mem::replace(&mut dialog.closed, true))
    }) {
        window.close_dialog(cx);
    }
}

pub fn dialog_surface(
    cx: &App,
    dialog: Dialog,
    window: &Window,
    title: impl Into<SharedString>,
    fraction: f32,
    maximum: f32,
    content: impl IntoElement,
) -> Dialog {
    let width = f32::from(window.viewport_size().width) * fraction;
    let title = title.into();
    dialog
        .title(
            div()
                .id("workbench-dialog-title")
                .role(Role::Heading)
                .aria_label(title.clone())
                .child(title),
        )
        .centered()
        .bg(cx.theme().popover)
        .rounded(px(12.))
        .border_color(cx.theme().border)
        .width(px(width.min(maximum)))
        .child(div().key_context(LOOKUP_DIALOG).child(content))
}

pub(crate) fn ref_dialog_shell(cx: &App, dialog: Dialog, window: &Window) -> Dialog {
    dialog
        .centered()
        .width((window.viewport_size().width * 0.9).min(px(480.)))
        .rounded(px(12.))
        .bg(cx.theme().popover)
        .border_color(cx.theme().border)
        .close_button(false)
}

pub(crate) fn ref_dialog_heading(
    cx: &App,
    id: &'static str,
    title: &str,
    focus: &FocusHandle,
    close: &FocusHandle,
) -> Div {
    div()
        .track_focus(focus)
        .relative()
        .min_h(px(24.))
        .child(
            div()
                .id(id)
                .role(Role::Heading)
                .aria_level(2)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(15.5))
                .line_height(px(24.))
                .pr(px(40.))
                .child(title.to_owned()),
        )
        .child(dialog_close(cx, close))
}

pub(crate) fn ref_dialog_footer(close: Button, action: Button) -> Div {
    div()
        .flex()
        .gap_2()
        .child(close.w(relative(0.3125)).flex_none())
        .child(action.flex_1())
}
