use crate::locale;
use gpui_kit::{
    base::{Button, Checkbox, CheckboxState},
    component::tooltip::Tooltip,
    prelude::*,
    *,
};

pub(super) fn branch(group: Div, name: &str) -> Div {
    let tooltip: SharedString = name.to_owned().into();
    group
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(14.))
        .line_height(px(20.))
        .child(
            div()
                .w(px(64.))
                .flex_none()
                .text_color(rgb(0x535359))
                .child(locale::branches("deleteDialog.branchLabel")),
        )
        .child(
            div()
                .id("branch-delete-name")
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    svg()
                        .path("icons/git-branch.svg")
                        .size(px(12.))
                        .flex_none()
                        .text_color(rgb(0x0485f7)),
                )
                .child(div().truncate().child(name.to_owned()))
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
        )
}

pub(super) fn remote(
    focus: &FocusHandle,
    checked: bool,
    enabled: bool,
    show_ring: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Div {
    let label = locale::branches("deleteDialog.alsoDeleteRemote");
    let control = div()
        .size(px(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(rgb(if checked {
            0x0485f7
        } else if enabled {
            0xf4f4f5
        } else {
            0xf0f0f2
        }))
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.10)).blur_radius(px(2.)),
        ])
        .when(checked, |mark| {
            mark.child(
                svg()
                    .path("icons/check.svg")
                    .size(px(10.))
                    .text_color(white()),
            )
        });
    div()
        .flex()
        .mt_3()
        .rounded(px(12.))
        .bg(rgb(0xececee))
        .p_3()
        .child(
            Checkbox::new("branch-delete-remote")
                .checked(checked)
                .disabled(!enabled)
                .track_focus(focus)
                .accessibility_label(label)
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .min_h(px(20.))
                .text_size(px(13.5))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if enabled { 0x1b1b1d } else { 0x848486 }))
                .when(enabled, |checkbox| checkbox.cursor_pointer())
                .child(
                    div()
                        .relative()
                        .size(px(16.))
                        .flex_none()
                        .when(show_ring, |ring| {
                            ring.child(
                                div()
                                    .absolute()
                                    .top(px(-4.))
                                    .left(px(-4.))
                                    .size(px(24.))
                                    .rounded(px(10.))
                                    .border_2()
                                    .border_color(rgb(0x0485f7)),
                            )
                        })
                        .child(control),
                )
                .child(label)
                .on_change(move |state, event, window, cx| {
                    if !matches!(event, ClickEvent::Keyboard(key) if key.button == KeyboardButton::Enter)
                    {
                        on_change(&(state == CheckboxState::Checked), window, cx);
                    }
                }),
        )
}

pub(super) fn confirm(button: Button) -> Button {
    button
        .bg(rgb(0xff383c))
        .border_color(transparent_black())
        .text_color(white())
        .hover(|button| button.bg(rgb(0xff5651)))
        .active(|button| button.bg(rgb(0xff5651)))
}
