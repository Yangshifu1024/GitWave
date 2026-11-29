//! First-launch workbench with no Workspace selected.
use crate::{
    history::icon,
    split::{self, Divider, Layout},
    ui,
};
use gpui_kit::{component::WindowExt, prelude::*, *};

fn label(english: &'static str, chinese: &'static str) -> &'static str {
    if crate::commit_header::chinese_ui() {
        chinese
    } else {
        english
    }
}

fn prompt(title: &'static str, description: &'static str, folder: bool) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p_8()
        .gap_3()
        .text_center()
        .when(folder, |d| {
            d.child(div().opacity(0.6).child(icon("folder-open", 22.)))
        })
        .child(
            div()
                .max_w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .max_w(px(320.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(rgb(0x55555b))
                        .child(description),
                ),
        )
}

fn mode_button(history: bool, compact: bool) -> impl IntoElement {
    let text = if history {
        label("History", "历史")
    } else {
        label("Changes", "变更")
    };
    gpui_kit::base::Button::new(text)
        .disabled(true)
        .accessibility_label(text)
        .flex()
        .items_center()
        .gap_2()
        .h(px(if compact { 28. } else { 32. }))
        .px_2()
        .text_size(px(if compact { 12. } else { 14. }))
        .opacity(0.45)
        .when(compact, |d| {
            d.rounded(px(6.)).aria_toggled(if history {
                Toggled::True
            } else {
                Toggled::False
            })
        })
        .when(compact && history, |d| {
            d.border_1().border_color(rgb(0xcbcbcf))
        })
        .when(!compact, |d| {
            d.w_full()
                .justify_start()
                .border_l(px(3.))
                .border_color(if history {
                    rgb(0x0485f7).into()
                } else {
                    transparent_black()
                })
                .child(icon(
                    if history {
                        "rotate-ccw-clock"
                    } else {
                        "file-diff"
                    },
                    16.,
                ))
        })
        .when(history && !compact, |d| {
            d.bg(rgb(0xd5e2ef)).font_weight(FontWeight::MEDIUM)
        })
        .child(text)
}

pub fn workbench(layout: &Entity<Layout>, window: &mut Window, cx: &mut App) -> Div {
    let hidden = layout.read(cx).sidebar_hidden;
    let focus = label("Focus diff", "专注 diff");
    let header = ui::workbench_header(layout, cx)
        .when(hidden, |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(mode_button(true, true))
                    .child(mode_button(false, true)),
            )
        })
        .when(!hidden, |d| {
            d.child(
                div()
                    .id("empty-history-heading")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(label("History", "历史"))
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label("History", "历史")),
            )
        })
        .child(div().flex_1())
        .child(
            gpui_kit::base::Button::new("empty-focus")
                .disabled(true)
                .accessibility_label(focus)
                .aria_toggled(Toggled::False)
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .opacity(0.5)
                .child(icon("maximize-2", 14.))
                .child(focus),
        );
    let main = div()
        .id("empty-workbench-main")
        .role(Role::Main)
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(0xf8f8f8))
        .child(header)
        .child(prompt(
            label("Select a workspace", "选择工作区"),
            label(
                "Choose or create a workspace in the sidebar to open repositories.",
                "请在侧边栏中选择或创建工作区以打开仓库。",
            ),
            false,
        ));
    let body = if hidden {
        main.into_any_element()
    } else {
        let sidebar = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xececee))
            .child(
                div()
                    .id("empty-navigation")
                    .role(Role::Navigation)
                    .aria_label(label("Repository navigation", "仓库导航"))
                    .flex_none()
                    .py_2()
                    .gap_1()
                    .flex()
                    .flex_col()
                    .border_b_1()
                    .border_color(rgb(0xdbdbdd))
                    .child(mode_button(true, false))
                    .child(mode_button(false, false)),
            )
            .child(prompt(
                label("No workspace selected", "未选择工作区"),
                label(
                    "Choose or create a workspace in the sidebar.",
                    "请在侧边栏中选择或创建工作区。",
                ),
                true,
            ));
        split::panes(Divider::Navigator, layout, sidebar, main, window, cx).into_any_element()
    };
    let log_title = label("Operation history", "操作记录");
    let footer = div()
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
                .px_3()
                .text_color(rgb(0x85858b))
                .child(label("No repository selected", "未选择仓库")),
        )
        .child(
            gpui_kit::base::Button::new("operation-history")
                .accessibility_label(log_title)
                .h(px(28.))
                .px_2()
                .flex()
                .items_center()
                .rounded(px(6.))
                .hover(|d| d.bg(rgb(0xdfdfdf)))
                .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                .child(log_title)
                .on_click(move |_, window, cx| {
                    window.open_dialog(cx, move |dialog, window, _| {
                        ui::dialog_surface(
                            dialog,
                            window,
                            log_title,
                            0.9,
                            640.,
                            div()
                                .py_1()
                                .text_color(rgb(0x85858b))
                                .text_size(px(14.))
                                .child(label(
                                    "No operations in this session.",
                                    "本次会话还没有操作。",
                                )),
                        )
                        .min_h(px(104.))
                    });
                }),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(div().flex_1().min_h_0().child(body))
        .child(footer)
}
