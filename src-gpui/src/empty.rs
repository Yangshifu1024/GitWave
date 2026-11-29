//! Workbench shell while no repository is active.
use crate::{
    Workbench,
    history::icon,
    split::{self, Divider},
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

#[derive(Default)]
pub struct Sections {
    branches_closed: bool,
    recovery_open: bool,
}

fn section_title(text: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(28.))
        .pb(px(4.))
        .px_3()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(0x55555b))
        .child(text)
}

fn disclosure(
    text: &'static str,
    expanded: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div().child(
        div()
            .id(text)
            .role(Role::Heading)
            .aria_level(3)
            .aria_label(text)
            .child(
                gpui_kit::base::Button::new("disclosure-trigger")
                    .accessibility_label(text)
                    .aria_expanded(expanded)
                    .w_full()
                    .h(px(28.))
                    .flex()
                    .justify_start()
                    .pb(px(4.))
                    .items_center()
                    .px_3()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(0x55555b))
                    .hover(|d| d.bg(rgb(0xf4f4f5)).text_color(rgb(0x1b1b1d)))
                    .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                    .child(text)
                    .on_click(click),
            ),
    )
}

fn repository_sections(view: &Workbench, cx: &Context<Workbench>) -> Stateful<Div> {
    let branches = label("Branches", "分支");
    let recovery = label("Recovery", "恢复");
    let branch_open = !view.sections.branches_closed;
    let recovery_open = view.sections.recovery_open;
    div()
        .id("empty-repository-sections")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .py_2()
        .gap_2()
        .child(
            div()
                .flex_none()
                .child(disclosure(
                    branches,
                    branch_open,
                    cx.listener(|v, _, _, cx| {
                        v.sections.branches_closed = !v.sections.branches_closed;
                        cx.notify();
                    }),
                ))
                .when(branch_open, |d| {
                    d.child(
                        div()
                            .id("empty-branches")
                            .role(Role::Region)
                            .aria_label(branches)
                            .w_full()
                            .px_3()
                            .pt(px(24.))
                            .pb(px(22.))
                            .text_center()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(0x85858b))
                            .child(label(
                                "Select a repository to view branches",
                                "选择仓库以查看分支",
                            )),
                    )
                }),
        )
        .child(section_title(label("Stash", "贮藏")))
        .child(section_title(label("Tags", "标签")))
        .child(section_title(label("Worktrees", "Worktree")))
        .child(
            div()
                .flex_none()
                .child(disclosure(
                    recovery,
                    recovery_open,
                    cx.listener(|v, _, _, cx| {
                        v.sections.recovery_open = !v.sections.recovery_open;
                        cx.notify();
                    }),
                ))
                .when(recovery_open, |d| {
                    d.child(
                        div()
                            .id("empty-recovery")
                            .role(Role::Region)
                            .aria_label(recovery)
                            .h(px(10.)),
                    )
                }),
        )
}

pub fn workbench(view: &Workbench, window: &mut Window, cx: &mut Context<Workbench>) -> Div {
    let layout = &view.layout;
    let selected = view.workspace.is_some();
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
        .child(if selected {
            prompt(
                label("No repository selected", "未选择仓库"),
                label(
                    "Select a repository from the sidebar to view history and diffs.",
                    "从侧边栏选择一个仓库，以查看历史和 diff。",
                ),
                false,
            )
        } else {
            prompt(
                label("Select a workspace", "选择工作区"),
                label(
                    "Choose or create a workspace in the sidebar to open repositories.",
                    "请在侧边栏中选择或创建工作区以打开仓库。",
                ),
                false,
            )
        });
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
            .child(if selected {
                repository_sections(view, cx).into_any_element()
            } else {
                prompt(
                    label("No workspace selected", "未选择工作区"),
                    label(
                        "Choose or create a workspace in the sidebar.",
                        "请在侧边栏中选择或创建工作区。",
                    ),
                    true,
                )
                .into_any_element()
            });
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
