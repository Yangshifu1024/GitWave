//! Repository-scoped commit message editor.
use crate::locale::{changes as text, workbench};
use gpui_kit::{
    component::{
        IndexPath,
        input::{Position, Textarea, TextareaState},
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    prelude::*,
    *,
};

const COMMIT_TYPES: [&str; 10] = [
    "feat", "fix", "chore", "docs", "style", "refactor", "perf", "test", "build", "ci",
];

fn message_whitespace(ch: char) -> bool {
    // Match JavaScript trim, including a BOM pasted into the draft field.
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

pub fn has_message(value: &str) -> bool {
    !value.trim_matches(message_whitespace).is_empty()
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
            .map_or(message, |body| body.trim_start_matches(message_whitespace))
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
        .bg(rgb(0xf1f1f2))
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

pub fn field(draft: &Draft, busy: bool, window: &Window, cx: &App) -> Div {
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
                .border_color(rgb(if focused { 0x0485f7 } else { 0xf1f1f2 }))
                .bg(rgb(0xf1f1f2))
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
                    .text_color(rgb(0x85858b))
                    .child(hint),
            )
        })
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
