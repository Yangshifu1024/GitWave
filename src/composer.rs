//! Repository-scoped commit message editor.
use crate::locale::{changes as text, web_whitespace, workbench};
use gpui_kit::{
    component::{
        IndexPath, WindowExt,
        dialog::DialogButtonProps,
        input::{Position, Textarea, TextareaState},
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    prelude::*,
    *,
};
use std::rc::Rc;

const COMMIT_TYPES: [&str; 10] = [
    "feat", "fix", "chore", "docs", "style", "refactor", "perf", "test", "build", "ci",
];

pub fn has_message(value: &str) -> bool {
    !value.trim_matches(web_whitespace).is_empty()
}

fn replace_prefix(message: &str, kind: &str) -> String {
    let prefix = message.bytes().take_while(u8::is_ascii_alphabetic).count();
    let body = if prefix == 0 {
        message
    } else {
        let after_name = &message[prefix..];
        let suffix = after_name
            .strip_prefix('(')
            .and_then(|scope| scope.split_once(')'))
            .map_or(after_name, |(_, suffix)| suffix);
        suffix
            .strip_prefix(':')
            .map_or(message, |body| body.trim_start_matches(web_whitespace))
    };
    format!("{kind}: {body}")
}

#[derive(Clone)]
pub struct Draft {
    pub input: Entity<TextareaState>,
    types: Entity<SelectState<SearchableVec<&'static str>>>,
}

impl Draft {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(text("messageBox", "placeholder"))
        });
        let label = workbench("commitType");
        let choices: Vec<_> = std::iter::once(label).chain(COMMIT_TYPES).collect();
        let types = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(choices),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let draft = input.downgrade();
        window
            .subscribe(&types, cx, move |types, event, window, _| {
                let SelectEvent::Confirm(Some(kind)) = event else {
                    return;
                };
                let kind = *kind;
                if kind == label {
                    return;
                }
                let draft = draft.clone();
                window.on_next_frame(move |window, cx| {
                    types.update(cx, |state, cx| {
                        state.set_selected_index(Some(IndexPath::new(0)), window, cx)
                    });
                    _ = draft.update(cx, |input, cx| {
                        let message = replace_prefix(&input.value(), kind);
                        input.replace_all(message, window, cx);
                        input.set_cursor_position(
                            Position::new(0, kind.len() as u32 + 2),
                            window,
                            cx,
                        );
                    });
                });
            })
            .detach();
        Self { input, types }
    }
}

fn commit_type(draft: &Draft, busy: bool) -> impl IntoElement {
    Select::new(&draft.types)
        .accessibility_label(workbench("commitType"))
        .disabled(busy)
        .w(px(175.))
        .max_w_full()
        .h(px(28.))
        .text_size(px(12.))
        .bg(rgb(crate::palette::panel()))
        .border_color(rgb(crate::palette::border()))
}

fn count_hint(value: &str) -> Option<String> {
    let length = value.encode_utf16().count();
    let first = value
        .split('\n')
        .next()
        .unwrap_or_default()
        .encode_utf16()
        .count();
    let key = match (length, first) {
        (0, _) => return None,
        (1..=9, _) => "charCount",
        (_, 73..) => "charCountFirstLine",
        _ => return None,
    };
    Some(
        text("messageBox", key)
            .replace("{{chars}}", &length.to_string())
            .replace("{{firstLine}}", &first.to_string()),
    )
}

pub fn field(draft: &Draft, busy: bool, amending: bool, window: &Window, cx: &App) -> Div {
    let value = draft.input.read(cx).value();
    let focused = draft.input.read(cx).focus_handle(cx).is_focused(window);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_2()
        .child(div().flex_none().child(commit_type(draft, busy)))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .rounded(px(6.))
                .border_1()
                .border_color(match (focused, amending) {
                    (true, _) => rgb(crate::palette::accent()),
                    // Web `border-warning/50` while amending. Light warning
                    // stays #f5a524; the edge follows the box surface.
                    (false, true) => rgb(0xf5a524).opacity(0.5),
                    (false, false) => rgb(crate::palette::border_default()),
                })
                .bg(rgb(crate::palette::elevated()))
                .child(
                    Textarea::new(&draft.input)
                        .aria_label(text("messageBox", "ariaLabel"))
                        .disabled(busy)
                        .appearance(false)
                        .bordered(false)
                        .h(relative(1.))
                        .text_size(px(14.))
                        .line_height(px(20.)),
                ),
        )
        .when_some(count_hint(&value), |editor, hint| {
            editor.child(
                div()
                    .flex_none()
                    .text_right()
                    .text_size(px(12.))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(hint),
            )
        })
}

pub fn prompt_provider(window: &mut Window, cx: &mut App) {
    let initial_focus = cx.focus_handle();
    let heading_focus = cx.focus_handle();
    let close = cx.focus_handle();
    let dismiss = initial_focus.clone();
    let configure = cx.focus_handle();
    let title = text("ai", "notConfiguredTitle");
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let (close_key, dismiss_key, configure_key) =
            (close.clone(), dismiss.clone(), configure.clone());
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .bg(rgb(crate::palette::elevated()))
            .rounded(px(12.))
            .border_color(rgb(crate::palette::border()))
            .close_button(false)
            .title(
                div()
                    .id("ai-provider-heading")
                    .role(Role::Group)
                    .aria_label(title)
                    .track_focus(&heading_focus)
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("ai-provider-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(title),
                    )
                    .child(crate::ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, w, cx| {
                if configure_key.is_focused(w) {
                    w.close_dialog(cx);
                    w.on_next_frame(|window, cx| {
                        window.dispatch_action(Box::new(crate::settings::Open), cx);
                    });
                    true
                } else {
                    close_key.is_focused(w) || dismiss_key.is_focused(w)
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .pr(px(40.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(text("ai", "notConfiguredDescription")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .mt(px(22.))
                            .child(
                                crate::ui::button(
                                    cx,
                                    text("action", "notNow"),
                                    true,
                                    |_, w, cx| {
                                        w.close_dialog(cx);
                                    },
                                )
                                .track_focus(&dismiss)
                                .flex_basis(px(0.))
                                .flex_grow(3.),
                            )
                            .child(
                                crate::ui::primary(
                                    cx,
                                    crate::ui::button(
                                        cx,
                                        text("action", "configure"),
                                        true,
                                        |_, w, cx| {
                                            w.close_dialog(cx);
                                            w.on_next_frame(|window, cx| {
                                                window.dispatch_action(
                                                    Box::new(crate::settings::Open),
                                                    cx,
                                                );
                                            });
                                        },
                                    ),
                                )
                                .track_focus(&configure)
                                .flex_basis(px(0.))
                                .flex_grow(7.),
                            ),
                    ),
            )
    });
    initial_focus.focus(window, cx);
}

pub fn confirm_amend(
    upstream: bool,
    window: &mut Window,
    cx: &mut App,
    confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let initial_focus = cx.focus_handle();
    let heading_focus = initial_focus.clone();
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let amend = cx.focus_handle();
    let confirm = Rc::new(confirm);
    let title = text("amend", "title");
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let (close_key, cancel_key, amend_key) = (close.clone(), cancel.clone(), amend.clone());
        let pointer_confirm = confirm.clone();
        let keyboard_confirm = confirm.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
            .bg(rgb(crate::palette::elevated()))
            .rounded(px(12.))
            .border_color(rgb(crate::palette::border()))
            .close_button(false)
            .title(
                div()
                    .id("amend-heading")
                    .role(Role::Group)
                    .aria_label(title)
                    .track_focus(&heading_focus)
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("amend-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(title),
                    )
                    .child(crate::ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, w, cx| {
                if amend_key.is_focused(w) {
                    keyboard_confirm(w, cx);
                    true
                } else {
                    close_key.is_focused(w) || cancel_key.is_focused(w)
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .pr(px(40.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(text("amend", "description")),
                    )
                    .when(upstream, |d| {
                        d.child(
                            div()
                                .p_2()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .rounded(px(6.))
                                .border_1()
                                // Web `border-warning/50` and `bg-warning/5`. Light
                                // warning stays #f5a524; the wash follows the dialog.
                                .border_color(rgb(0xf5a524).opacity(0.5))
                                .bg(rgb(0xf5a524).opacity(0.05))
                                .text_color(rgb(0x535359))
                                .child(text("amend", "pushedWarning")),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .mt(px(if upstream { 6. } else { 22. }))
                            .child(
                                crate::ui::button(
                                    cx,
                                    text("action", "cancel"),
                                    true,
                                    |_, w, cx| {
                                        w.close_dialog(cx);
                                    },
                                )
                                .track_focus(&cancel)
                                .flex_basis(px(0.))
                                .flex_grow(3.),
                            )
                            .child(
                                crate::ui::primary(
                                    cx,
                                    crate::ui::button(
                                        cx,
                                        text("amend", "confirm"),
                                        true,
                                        move |_, w, cx| {
                                            pointer_confirm(w, cx);
                                            w.close_dialog(cx);
                                        },
                                    ),
                                )
                                .track_focus(&amend)
                                .flex_basis(px(0.))
                                .flex_grow(7.),
                            ),
                    ),
            )
    });
    initial_focus.focus(window, cx);
}

#[cfg(test)]
mod tests {
    use super::{has_message, replace_prefix};
    #[test]
    fn commit_type_replaces_scoped_prefix_without_losing_the_body() {
        assert_eq!(
            replace_prefix("fix(code): old\n\nbody", "docs"),
            "docs: old\n\nbody"
        );
        assert_eq!(
            replace_prefix("更新说明\n\n正文", "docs"),
            "docs: 更新说明\n\n正文"
        );
        assert_eq!(replace_prefix("feat(api)", "fix"), "fix: feat(api)");
    }

    #[test]
    fn pasted_bom_is_blank_like_in_the_web_editor() {
        assert!(!has_message(" \u{feff}\n"));
        assert!(has_message("\u{feff}docs: update"));
        assert_eq!(replace_prefix("fix:\u{feff}title", "docs"), "docs: title");
    }
}
