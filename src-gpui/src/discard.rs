//! Confirm the exact set of unstaged files before restoring or deleting them.
use crate::{history::icon, locale, ui};
use gitwave_core::domain::working_copy::{FileChange, FileStatusKind};
use gpui_kit::{
    base::{Popover, actions::Confirm},
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};
use std::{cell::Cell, rc::Rc};

pub(crate) const MENU_CONTEXT: &str = "GitWaveDiscardMenu";

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", Unbind("root::Tab".into()), Some(MENU_CONTEXT)),
        KeyBinding::new(
            "shift-tab",
            Unbind("root::TabPrev".into()),
            Some(MENU_CONTEXT),
        ),
    ]);
}

pub struct MenuFocus {
    pub trigger: FocusHandle,
    menu: FocusHandle,
    items: [FocusHandle; 2],
}

impl MenuFocus {
    pub fn new(cx: &mut App) -> Self {
        Self {
            trigger: cx.focus_handle(),
            menu: cx.focus_handle(),
            items: std::array::from_fn(|_| cx.focus_handle()),
        }
    }
}

pub fn more(
    focus: &MenuFocus,
    enabled: bool,
    has_selection: bool,
    request: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let trigger = focus.trigger.clone();
    let open_last = Rc::new(Cell::new(false));
    let trigger_direction = open_last.clone();
    let button = move |open| {
        div()
            .id("unstaged-file-actions")
            .role(Role::Button)
            .aria_label(locale::workbench("fileActions"))
            .aria_expanded(open)
            .track_focus(&trigger)
            .tab_stop(enabled)
            .h(px(28.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .text_size(px(12.))
            .text_color(rgb(0x333337))
            .a11y_synthetic_children(move |tree| {
                let node = tree.parent_node();
                if enabled {
                    node.add_action(accesskit::Action::Click);
                } else {
                    node.set_disabled();
                }
            })
            .when(enabled, |button| {
                button
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(0xdfdfdf)))
                    .focus_visible(|d| d.border_1().border_color(rgb(0x0485f7)))
                    .on_key_down(move |event, window, cx| {
                        let key = event.keystroke.key.as_str();
                        if matches!(key, "up" | "down") {
                            trigger_direction.set(key == "up");
                            window.prevent_default();
                            cx.stop_propagation();
                            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
                        }
                    })
            })
            .when(open, |button| button.bg(rgb(0xdfdfdf)))
            .when(!enabled, |button| button.opacity(0.5))
            .child(locale::workbench("more"))
            .child(icon("chevron-down", 12.))
    };
    if !enabled {
        return button(false).into_any_element();
    }

    let first = focus.items[0].clone();
    let last = focus.items[usize::from(has_selection)].clone();
    let items = focus.items.clone();
    let menu = focus.menu.clone();
    let request = Rc::new(request);
    Popover::new("unstaged-actions-menu")
        .anchor(Anchor::TopRight)
        .offset(px(5.))
        .trigger_with(move |open, _, _| button(open).into_any_element())
        .track_focus(&focus.menu)
        .on_open_change(move |open, window, cx| {
            let use_last = open_last.replace(false);
            if *open && window.last_input_was_keyboard() {
                if use_last {
                    last.focus(window, cx);
                } else {
                    first.focus(window, cx);
                }
            }
        })
        .content(move |_, _, cx| {
            let labels = [
                locale::changes("action", "discardAll"),
                locale::changes("action", "discard"),
            ];
            let keys = items.clone();
            let keyboard = request.clone();
            div()
                .id("discard-menu")
                .key_context(MENU_CONTEXT)
                .role(Role::Menu)
                .aria_label(locale::workbench("fileActions"))
                .track_focus(&menu)
                .flex()
                .flex_col()
                .w(px(180.))
                .p(px(9.))
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(0xcbcbcf))
                .bg(rgb(0xf4f4f5))
                .shadow_lg()
                .capture_key_down(cx.listener(move |state, event: &KeyDownEvent, window, cx| {
                    let current = keys.iter().position(|item| item.is_focused(window));
                    let last = usize::from(has_selection);
                    let next = match event.keystroke.key.as_str() {
                        "home" => Some(0),
                        "end" => Some(last),
                        "up" => Some(if current == Some(last) { 0 } else { last }),
                        "down" => Some(if current == Some(0) { last } else { 0 }),
                        "enter" | "space" => {
                            if let Some(index) = current.filter(|index| *index <= last) {
                                state.dismiss(window, cx);
                                keyboard(index == 1, window, cx);
                            }
                            None
                        }
                        "tab" => None,
                        _ => return,
                    };
                    if let Some(index) = next {
                        keys[index].focus(window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }))
                .children(labels.into_iter().enumerate().map(|(index, label)| {
                    let request = request.clone();
                    let enabled = index == 0 || has_selection;
                    div()
                        .id(("discard-menu-item", index))
                        .role(Role::MenuItem)
                        .aria_label(label)
                        .track_focus(&items[index])
                        .tab_stop(false)
                        .h(px(38.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .justify_start()
                        .rounded(px(6.))
                        .text_size(px(14.))
                        .text_color(rgb(if enabled { 0xff3737 } else { 0xf78989 }))
                        .when(enabled, |item| {
                            item.cursor_pointer()
                                .hover(|d| d.bg(rgb(0xdfdfe1)))
                                .focus_visible(|d| d.bg(rgb(0xdfdfe1)))
                                .on_click(cx.listener(move |state, _, window, cx| {
                                    state.dismiss(window, cx);
                                    request(index == 1, window, cx);
                                }))
                        })
                        .when(!enabled, |item| {
                            item.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                        })
                        .child(label)
                }))
        })
        .into_any_element()
}

pub fn confirm(
    files: &[FileChange],
    window: &mut Window,
    cx: &mut App,
    submit: impl Fn(&mut Window, &mut App) + 'static,
) {
    let count = files.len().to_string();
    let (title, description, label) = if let [file] = files {
        let untracked = file.kind == FileStatusKind::Untracked;
        (
            locale::changes("discard", "singleTitle").replace("{{path}}", &file.path),
            locale::changes(
                "discard",
                if untracked {
                    "singleUntrackedDescription"
                } else {
                    "singleTrackedDescription"
                },
            )
            .replace("{{path}}", &file.path),
            if untracked {
                locale::changes("discard", "deleteFile")
            } else {
                locale::changes("action", "discard")
            }
            .to_owned(),
        )
    } else {
        let includes_untracked = files
            .iter()
            .any(|file| file.kind == FileStatusKind::Untracked);
        (
            locale::changes("discard", "multiTitle").replace("{{files}}", &count),
            locale::changes(
                "discard",
                if includes_untracked {
                    "multiUntrackedDescription"
                } else {
                    "multiTrackedDescription"
                },
            )
            .replace("{{files}}", &count),
            locale::changes("discard", "multiConfirm").replace("{{files}}", &count),
        )
    };
    let initial = cx.focus_handle();
    let header = initial.clone();
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let discard = cx.focus_handle();
    let submit = Rc::new(submit);
    window.open_dialog(cx, move |dialog, window, _| {
        let close_key = close.clone();
        let cancel_key = cancel.clone();
        let discard_key = discard.clone();
        let keyboard = submit.clone();
        let pointer = submit.clone();
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .pr(px(40.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(0x535359))
                    .child(description.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt(px(38.))
                    .child(
                        ui::button(locale::changes("action", "cancel"), true, |_, w, cx| {
                            w.close_dialog(cx);
                        })
                        .track_focus(&cancel)
                        .flex_basis(px(0.))
                        .flex_grow(3.),
                    )
                    .child(
                        ui::button(label.clone(), true, move |_, w, cx| {
                            pointer(w, cx);
                            w.close_dialog(cx);
                        })
                        .track_focus(&discard)
                        .flex_basis(px(0.))
                        .flex_grow(7.)
                        .bg(rgb(0xff3737))
                        .border_color(transparent_black())
                        .text_color(white())
                        .hover(|button| button.bg(rgb(0xe62e2e))),
                    ),
            );
        ui::dialog_surface(dialog, window, title.clone(), 0.9, 480., body)
            .close_button(false)
            .title(
                div()
                    .id("discard-heading")
                    .role(Role::Group)
                    .aria_label(title.clone())
                    .track_focus(&header)
                    .relative()
                    .pr(px(40.))
                    .child(
                        div()
                            .id("discard-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.clone()),
                    )
                    .child(ui::dialog_close(&close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, w, cx| {
                if discard_key.is_focused(w) {
                    keyboard(w, cx);
                    true
                } else {
                    close_key.is_focused(w) || cancel_key.is_focused(w)
                }
            }))
    });
    initial.focus(window, cx);
}
