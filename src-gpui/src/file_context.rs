//! Context actions for one unstaged file.
use crate::{discard::MENU_CONTEXT, locale};
use gitwave_core::domain::working_copy::{FileChange, FileStatusKind};
use gpui_kit::{component::tooltip::Tooltip, prelude::*, *};

#[derive(Clone, Copy)]
pub enum Action {
    Discard,
    Ignore,
}

pub struct Menu {
    pub file: FileChange,
    pub source: FocusHandle,
    origin: Point<Pixels>,
    root: FocusHandle,
    items: [FocusHandle; 2],
}

impl Menu {
    pub fn open(
        file: FileChange,
        source: FocusHandle,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let menu = Self {
            file,
            source,
            origin,
            root: cx.focus_handle(),
            items: std::array::from_fn(|_| cx.focus_handle()),
        };
        menu.root.focus(window, cx);
        menu
    }

    fn enabled(&self) -> [(usize, bool); 2] {
        [
            (0, self.file.kind != FileStatusKind::Renamed),
            (
                1,
                self.file.kind == FileStatusKind::Untracked && self.file.path != ".gitignore",
            ),
        ]
    }

    pub fn render(
        &self,
        close: impl Fn(&mut Window, &mut App) + Clone + 'static,
        apply: impl Fn(Action, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let path = SharedString::from(self.file.path.clone());
        let items = self.items.clone();
        let keys = self.items.clone();
        let actions = [Action::Discard, Action::Ignore];
        let enabled = self.enabled();
        let keyboard_close = close.clone();
        let outside = close.clone();
        let keyboard_apply = apply.clone();
        let descriptions = [
            locale::changes("discard", "renamedDisabled"),
            locale::changes(
                "ignore",
                if self.file.path == ".gitignore" {
                    "ignoreGitignoreDisabled"
                } else {
                    "onlyUntrackedDisabled"
                },
            ),
        ];
        let menu = div()
            .id("file-context-menu")
            .key_context(MENU_CONTEXT)
            .role(Role::Menu)
            .aria_label(path.clone())
            .track_focus(&self.root)
            .occlude()
            .flex()
            .flex_col()
            .w(px(180.))
            .max_w(px(260.))
            .p(px(5.))
            .pb(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(0xcbcbcf))
            .bg(rgb(0xf4f4f5))
            .shadow_lg()
            .capture_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let mut available = enabled
                    .into_iter()
                    .filter_map(|(i, active)| active.then_some(i));
                let first = available.next();
                let last = available.next_back().or(first);
                let current = keys.iter().position(|item| item.is_focused(window));
                let next = match key {
                    "home" if current.is_some() => first,
                    "end" if current.is_some() => last,
                    "up" | "down" | "home" | "end" if current.is_none() => None,
                    "down" => {
                        if current == first {
                            last
                        } else {
                            first
                        }
                    }
                    "up" => {
                        if current == last {
                            first
                        } else {
                            last
                        }
                    }
                    "escape" => {
                        keyboard_close(window, cx);
                        None
                    }
                    "enter" | "space" => {
                        if let Some(i) = current.filter(|i| enabled[*i].1) {
                            keyboard_apply(actions[i], window, cx);
                        }
                        None
                    }
                    "tab" if current.is_none() && !event.keystroke.modifiers.shift => first,
                    "tab" => None,
                    _ => return,
                };
                if let Some(i) = next {
                    keys[i].focus(window, cx);
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(
                div()
                    .px(px(10.))
                    .h(px(35.))
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(div().truncate().child(path)),
            )
            .child(div().mx_1().my_1().h(px(1.)).bg(rgb(0xdbdbdd)))
            .children(
                [
                    (locale::changes("discard", "menu"), "trash"),
                    (locale::changes("ignore", "menu"), "eye-off"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (label, symbol))| {
                    let apply = apply.clone();
                    let active = enabled[i].1;
                    let description = descriptions[i];
                    div()
                        .id(("file-context-action", i))
                        .role(Role::MenuItem)
                        .aria_label(label)
                        .track_focus(&items[i])
                        .tab_stop(false)
                        .h(px(40.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(6.))
                        .text_size(px(14.))
                        .text_color(rgb(if i == 0 { 0xff3737 } else { 0x27272a }))
                        .when(active, |row| {
                            row.cursor_pointer()
                                .hover(|row| row.bg(rgb(0xdfdfe1)))
                                .focus_visible(|row| row.bg(rgb(0xdfdfe1)))
                                .on_click(move |_, window, cx| apply(actions[i], window, cx))
                        })
                        .when(!active, |row| {
                            row.opacity(0.5)
                                .tooltip(move |w, cx| Tooltip::new(description).build(w, cx))
                                .a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                        })
                        .child(
                            svg()
                                .path(format!("icons/{symbol}.svg"))
                                .size(px(14.))
                                .text_color(rgb(if i == 0 { 0xff3737 } else { 0x27272a })),
                        )
                        .child(label)
                }),
            );

        deferred(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("file-context-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            outside(window, cx);
                            cx.stop_propagation();
                        })
                        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                            close(window, cx);
                            cx.stop_propagation();
                        }),
                )
                .child(
                    anchored()
                        .position(self.origin + point(px(0.), px(3.)))
                        .snap_to_window_with_margin(px(6.))
                        .child(menu),
                ),
        )
        .with_priority(gpui_kit::base::POPUP_PRIORITY)
        .into_any_element()
    }
}
