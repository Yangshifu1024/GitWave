//! Shared workbench controls used in native dialogs and revision tools.
use gpui_kit::{component::dialog::Dialog, prelude::*, *};

const LOOKUP_DIALOG: &str = "GitWaveLookup";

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
    div()
        .flex_none()
        .h(px(40.))
        .px_2()
        .gap_2()
        .flex()
        .items_center()
        .bg(rgb(0xf5f5f6))
        .border_b_1()
        .border_color(rgb(0xdbdbdd))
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
                .hover(|d| d.bg(rgb(0xdfdfdf)))
                .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                .child(crate::history::icon(
                    if hidden {
                        "panel-left-open"
                    } else {
                        "panel-left-close"
                    },
                    16.,
                ))
                .on_click(move |_, _, cx| {
                    layout.update(cx, |l, cx| {
                        l.sidebar_hidden = !l.sidebar_hidden;
                        cx.notify();
                    })
                }),
        )
}

pub fn button(
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    let label = label.into();
    gpui_kit::base::Button::new(label.clone())
        .disabled(!enabled)
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(0xcbcbcf))
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .hover(|d| d.bg(rgb(0xdfdfdf)))
        .focus_visible(|d| d.border_color(rgb(0x0485f7)))
        .when(!enabled, |d| d.opacity(0.45))
        .accessibility_label(label.clone())
        .child(label)
        .on_click(on_click)
}

pub fn dialog_surface(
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
        .bg(rgb(0xf4f4f5))
        .rounded(px(12.))
        .border_color(rgb(0xdbdbdd))
        .width(px(width.min(maximum)))
        .child(div().key_context(LOOKUP_DIALOG).child(content))
}
