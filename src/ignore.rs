//! Select the pattern to append to the repository's .gitignore.
use crate::{fonts, locale, ui};
use gpui_kit::{
    base::{Radio, RadioGroup},
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};
use std::rc::Rc;

fn options(path: &str) -> Vec<(&'static str, SharedString)> {
    let full = path
        .trim_matches(locale::web_whitespace)
        .trim_end_matches('/');
    let (parent, name) = full.rsplit_once('/').unwrap_or(("", full));
    let mut items = vec![("filePath", full.to_owned().into())];
    if !parent.is_empty() {
        items.push(("directory", format!("{parent}/").into()));
    }
    if let Some(dot) = name.rfind('.').filter(|&dot| dot > 0) {
        items.push(("extension", format!("*{}", &name[dot..]).into()));
    }
    items
}

struct Choice {
    items: Vec<(&'static str, SharedString)>,
    focus: Vec<FocusHandle>,
    selected: usize,
}

impl Choice {
    fn select(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = i;
        self.focus[i].focus(window, cx);
        cx.notify();
    }

    fn pattern(&self) -> String {
        self.items[self.selected].1.to_string()
    }
}

impl Render for Choice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        RadioGroup::new("ignore-scope")
            .aria_label(locale::changes("ignore", "scopeLabel"))
            .rounded(px(12.))
            .bg(rgb(crate::palette::canvas()))
            .p_3()
            .gap_1()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(|choice, event: &KeyDownEvent, window, cx| {
                let count = choice.items.len();
                let next = match event.keystroke.key.as_str() {
                    "down" | "right" => (choice.selected + 1) % count,
                    "up" | "left" => (choice.selected + count - 1) % count,
                    _ => return,
                };
                choice.select(next, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }))
            .children(self.items.iter().enumerate().map(|(i, (label, value))| {
                let label = locale::changes("ignore", label);
                let selected = i == self.selected;
                let choose = cx.listener(move |choice, _, window, cx| choice.select(i, window, cx));
                Radio::new(("ignore-option", i))
                    .track_focus(&self.focus[i])
                    .tab_stop(selected)
                    .checked(selected)
                    .accessibility_label(format!("{label} {value}"))
                    .on_change(move |_, event, window, cx| choose(event, window, cx))
                    .h(px(38.))
                    .w_full()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(if selected {
                        crate::palette::accent()
                    } else {
                        crate::palette::border_default()
                    }))
                    .when(selected, |item| {
                        item.bg(rgb(crate::palette::accent_wash(5))).shadow(vec![
                            BoxShadow::new(
                                px(0.),
                                px(0.),
                                rgba(crate::palette::accent_rgba(0x4d)).into(),
                            )
                            .spread_radius(px(1.)),
                        ])
                    })
                    .cursor_pointer()
                    .px_3()
                    .gap_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().flex_none().text_size(px(14.)).child(label))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font(fonts::mono())
                            .text_size(px(fonts::mono_px(12.)))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .child(value.clone()),
                    )
            }))
    }
}

pub fn confirm(
    path: &str,
    window: &mut Window,
    cx: &mut App,
    submit: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let title = locale::changes("ignore", "title");
    let description = locale::changes("ignore", "description");
    let initial = cx.focus_handle();
    let heading = initial.clone();
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let add = cx.focus_handle();
    let submit = Rc::new(submit);
    let items = options(path);
    let choice = cx.new(|cx| Choice {
        focus: (0..items.len()).map(|_| cx.focus_handle()).collect(),
        items,
        selected: 0,
    });

    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let keys = (close.clone(), cancel.clone(), add.clone());
        let click_submit = submit.clone();
        let key_submit = submit.clone();
        let click_choice = choice.clone();
        let key_choice = choice.clone();
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .pr(px(13.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(description),
            )
            .child(choice.clone())
            .child(
                div()
                    .mt(px(14.))
                    .flex()
                    .gap_2()
                    .child(
                        ui::button(
                            cx,
                            locale::changes("action", "cancel"),
                            true,
                            |_, window, cx| {
                                window.close_dialog(cx);
                            },
                        )
                        .track_focus(&cancel)
                        .flex_basis(px(0.))
                        .flex_grow(3.),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                locale::changes("action", "add"),
                                true,
                                move |_, window, cx| {
                                    click_submit(click_choice.read(cx).pattern(), window, cx);
                                    window.close_dialog(cx);
                                },
                            ),
                        )
                        .track_focus(&add)
                        .flex_basis(px(0.))
                        .flex_grow(7.),
                    ),
            );
        ui::dialog_surface(cx, dialog, window, title, 0.9, 480., content)
            .close_button(false)
            .title(
                div()
                    .id("ignore-heading")
                    .role(Role::Group)
                    .aria_label(title)
                    .track_focus(&heading)
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("ignore-title")
                            .role(Role::Heading)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if keys.2.is_focused(window) {
                    key_submit(key_choice.read(cx).pattern(), window, cx);
                    true
                } else {
                    keys.0.is_focused(window) || keys.1.is_focused(window)
                }
            }))
    });
    initial.focus(window, cx);
}

#[cfg(test)]
mod tests {
    use super::options;

    #[test]
    fn supplies_the_original_pattern_choices_for_nested_files_and_dotfiles() {
        let values = |path| {
            options(path)
                .into_iter()
                .map(|(_, pattern)| pattern.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            values("src/archive.tar.gz"),
            ["src/archive.tar.gz", "src/", "*.gz"]
        );
        assert_eq!(values(".env"), [".env"]);
        assert_eq!(values("  src/nested/// "), ["src/nested", "src/"]);
        assert_eq!(values("\u{85}notes.txt"), ["\u{85}notes.txt", "*.txt"]);
    }
}
