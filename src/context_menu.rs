//! The pointer-anchored context menu shared by the file and branch panels.
use gpui_kit::{component::tooltip::Tooltip, prelude::*, *};
use std::{cell::Cell, rc::Rc};

pub const MENU_CONTEXT: &str = "GitWaveContextMenu";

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

pub struct Item<A> {
    pub action: A,
    pub label: SharedString,
    pub icon: &'static str,
    pub enabled: bool,
    pub dangerous: bool,
    pub disabled_hint: Option<&'static str>,
    pub separator_before: bool,
}

#[derive(Clone)]
pub(crate) struct Submenu<A> {
    parent: usize,
    entries: Rc<[(A, SharedString, FocusHandle)]>,
    open: Rc<Cell<bool>>,
    scroll: ScrollHandle,
}

impl<A: Copy + 'static> Submenu<A> {
    pub(crate) fn new(
        parent: usize,
        entries: impl IntoIterator<Item = (A, SharedString)>,
        cx: &mut App,
    ) -> Self {
        Self {
            parent,
            entries: entries
                .into_iter()
                .map(|(action, label)| (action, label, cx.focus_handle()))
                .collect::<Vec<_>>()
                .into(),
            open: Rc::new(Cell::new(false)),
            scroll: ScrollHandle::new(),
        }
    }

    fn set_open(&self, open: bool, window: &mut Window) {
        if open != self.open.replace(open) {
            if open {
                self.scroll.scroll_to_item(0);
            }
            window.refresh();
        }
    }

    fn focus_first(&self, window: &mut Window, cx: &mut App) {
        self.set_open(true, window);
        if let Some((_, _, focus)) = self.entries.first() {
            focus.focus(window, cx);
        }
    }

    fn has_focus(&self, window: &Window) -> bool {
        self.entries
            .iter()
            .any(|(_, _, focus)| focus.is_focused(window))
    }

    fn keyboard(
        &self,
        key: &str,
        parent: &FocusHandle,
        apply: &impl Fn(A, &mut Window, &mut App),
        enabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(index) = self
            .entries
            .iter()
            .position(|(_, _, focus)| focus.is_focused(window))
        else {
            return false;
        };
        if !enabled {
            parent.focus(window, cx);
            self.set_open(false, window);
            return true;
        }
        let len = self.entries.len();
        let target = match key {
            "home" => 0,
            "end" => len - 1,
            "down" => (index + 1) % len,
            "up" => (index + len - 1) % len,
            "left" | "escape" => {
                parent.focus(window, cx);
                self.set_open(false, window);
                return true;
            }
            "enter" | "space" => {
                apply(self.entries[index].0, window, cx);
                return true;
            }
            "tab" => return true,
            _ => return false,
        };
        self.entries[target].2.focus(window, cx);
        self.scroll.scroll_to_item(target);
        true
    }

    fn render(
        &self,
        id: &'static str,
        label: SharedString,
        enabled: bool,
        apply: impl Fn(A, &mut Window, &mut App) + Clone + 'static,
    ) -> impl IntoElement {
        div()
            .id((id, 1u32))
            .absolute()
            .top_0()
            .left_full()
            .ml(px(2.))
            .w(px(160.))
            .max_h(px(300.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .occlude()
            .role(Role::Menu)
            .aria_label(label)
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(crate::palette::border_default()))
            .bg(rgb(crate::palette::elevated()))
            .p(px(5.))
            .shadow_lg()
            .children(
                self.entries
                    .iter()
                    .enumerate()
                    .map(|(index, (action, label, focus))| {
                        let action = *action;
                        let apply = apply.clone();
                        div()
                            .id(("context-submenu-action", index))
                            .role(Role::MenuItem)
                            .aria_label(label.clone())
                            .track_focus(focus)
                            .tab_stop(false)
                            .flex()
                            .items_center()
                            .h(px(36.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .text_size(px(14.))
                            .when(enabled, |row| {
                                row.cursor_pointer()
                                    .hover(|row| row.bg(rgb(crate::palette::row_hover())))
                                    .focus_visible(|row| row.bg(rgb(crate::palette::row_hover())))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        apply(action, window, cx);
                                    })
                            })
                            .when(!enabled, |row| {
                                row.opacity(0.5).a11y_synthetic_children(|tree| {
                                    tree.parent_node().set_disabled()
                                })
                            })
                            .child(div().truncate().child(label.clone()))
                    }),
            )
    }
}

#[derive(Clone, Copy)]
pub enum MenuLayout {
    Labelled,
    History,
    Dropdown,
    Context,
}

pub struct Menu<const N: usize> {
    origin: Point<Pixels>,
    layout: MenuLayout,
    root: FocusHandle,
    items: [FocusHandle; N],
}

impl<const N: usize> Menu<N> {
    pub fn open(origin: Point<Pixels>, window: &mut Window, cx: &mut App) -> Self {
        Self::with_layout(origin, MenuLayout::Labelled, window, cx)
    }

    pub fn with_layout(
        origin: Point<Pixels>,
        layout: MenuLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let menu = Self {
            origin,
            layout,
            root: cx.focus_handle(),
            items: std::array::from_fn(|_| cx.focus_handle()),
        };
        if matches!(layout, MenuLayout::Dropdown)
            && window.last_input_was_keyboard()
            && let Some(first) = menu.items.first()
        {
            first.focus(window, cx);
        } else {
            menu.root.focus(window, cx);
        }
        menu
    }

    pub fn render<A: Copy + 'static>(
        &self,
        id: &'static str,
        label: SharedString,
        items: [Item<A>; N],
        close: impl Fn(&mut Window, &mut App) + Clone + 'static,
        apply: impl Fn(A, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        self.render_with_submenu(id, label, items, None, close, apply)
    }

    pub(crate) fn render_with_submenu<A: Copy + 'static>(
        &self,
        id: &'static str,
        label: SharedString,
        items: [Item<A>; N],
        submenu: Option<&Submenu<A>>,
        close: impl Fn(&mut Window, &mut App) + Clone + 'static,
        apply: impl Fn(A, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let keys = self.items.clone();
        let actions = items.each_ref().map(|item| item.action);
        let enabled = items.each_ref().map(|item| item.enabled);
        let keyboard_close = close.clone();
        let outside = close.clone();
        let keyboard_apply = apply.clone();
        let keyboard_submenu = submenu.cloned();
        let (width, item_height, padding_top, padding_bottom, offset) = match self.layout {
            MenuLayout::Labelled => (180., 40., 5., 6., 3.),
            MenuLayout::History => (196., 40., 6., 6., 3.),
            MenuLayout::Dropdown => (180., 39., 7., 8., 6.),
            MenuLayout::Context => (160., 32., 4., 4., 2.),
        };
        let width = px(width);
        let history = matches!(self.layout, MenuLayout::History);
        let separator_padding = px(if history { 6. } else { 4. });
        let separator_inset = px(if history { 8. } else { 0. });
        let align_right = matches!(self.layout, MenuLayout::Dropdown);
        let icon_size = px(if align_right { 13. } else { 14. });
        let menu = div()
            .id(id)
            .key_context(MENU_CONTEXT)
            .role(Role::Menu)
            .aria_label(label.clone())
            .track_focus(&self.root)
            .occlude()
            .flex()
            .flex_col()
            .w(width)
            .max_w(px(260.))
            .px(px(5.))
            .pt(px(padding_top))
            .pb(px(padding_bottom))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(crate::palette::border_default()))
            .bg(rgb(crate::palette::elevated()))
            .when(matches!(self.layout, MenuLayout::Labelled), |menu| {
                menu.shadow_lg()
            })
            .when(!matches!(self.layout, MenuLayout::Labelled), |menu| {
                // GPUI takes Gaussian sigma, which is half the CSS blur radius.
                menu.shadow(vec![
                    BoxShadow::new(px(0.), px(12.), hsla(0., 0., 0., 0.18)).blur_radius(px(16.)),
                    BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.08)).blur_radius(px(2.)),
                ])
            })
            .capture_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let candidates = || (0..N).filter(|&i| enabled[i]);
                let first = candidates().next();
                let last = candidates().next_back();
                let current = keys.iter().position(|item| item.is_focused(window));
                if let Some(submenu) = keyboard_submenu.as_ref() {
                    if submenu.open.get()
                        && submenu.keyboard(
                            key,
                            &keys[submenu.parent],
                            &keyboard_apply,
                            enabled[submenu.parent],
                            window,
                            cx,
                        )
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    if current == Some(submenu.parent)
                        && enabled[submenu.parent]
                        && matches!(key, "right" | "enter" | "space")
                    {
                        submenu.focus_first(window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                }
                let next = match (key, current) {
                    ("home", Some(_)) => first,
                    ("end", Some(_)) => last,
                    ("down", Some(i)) => candidates().find(|&j| i < j).or(first),
                    ("up", Some(i)) => candidates().rfind(|&j| j < i).or(last),
                    ("up" | "down" | "home" | "end", None) => None,
                    ("escape", _) => {
                        keyboard_close(window, cx);
                        None
                    }
                    ("enter" | "space", _) => {
                        if let Some(i) = current.filter(|&i| enabled[i]) {
                            keyboard_apply(actions[i], window, cx);
                        }
                        None
                    }
                    ("tab", None) if !event.keystroke.modifiers.shift => first,
                    ("tab", _) => None,
                    _ => return,
                };
                if let Some(i) = next {
                    keys[i].focus(window, cx);
                    if let Some(submenu) = &keyboard_submenu
                        && i != submenu.parent
                    {
                        submenu.set_open(false, window);
                    }
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .when(matches!(self.layout, MenuLayout::Labelled), |menu| {
                menu.child(
                    div()
                        .px(px(10.))
                        .h(px(35.))
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(div().truncate().child(label)),
                )
                .child(
                    div()
                        .mx_2()
                        .mt_1()
                        .mb(px(6.))
                        .h(px(1.))
                        .bg(rgb(crate::palette::border())),
                )
            })
            .children(items.into_iter().enumerate().flat_map(|(i, item)| {
                let apply = apply.clone();
                let parent = submenu.filter(|menu| menu.parent == i);
                let clicked = parent.cloned();
                let hovered = submenu.cloned();
                let sibling_focus = if item.enabled {
                    self.items[i].clone()
                } else {
                    self.root.clone()
                };
                let submenu_label = item.label.clone();
                let color = rgb(if item.dangerous {
                    0xff3737
                } else {
                    crate::palette::text_primary()
                });
                let separator = item.separator_before.then(|| {
                    div()
                        .mx(separator_inset)
                        .my(separator_padding)
                        .h(px(1.))
                        .bg(rgb(crate::palette::border()))
                        .into_any_element()
                });
                let row = div()
                    .id(("context-menu-action", i))
                    .role(Role::MenuItem)
                    .aria_label(item.label.clone())
                    .track_focus(&self.items[i])
                    .tab_stop(false)
                    .h(px(item_height))
                    .when(submenu.is_some(), |row| {
                        row.relative().on_hover(move |hovered_now, window, cx| {
                            if *hovered_now && let Some(menu) = hovered.as_ref() {
                                let show = menu.parent == i && item.enabled;
                                if !show && menu.has_focus(window) {
                                    sibling_focus.focus(window, cx);
                                }
                                menu.set_open(show, window);
                            }
                        })
                    })
                    .px(px(11.))
                    .when(history, |row| row.pr(px(4.)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .text_size(px(14.))
                    .text_color(color)
                    .when(item.enabled, |row| {
                        row.cursor_pointer()
                            .hover(|row| row.bg(rgb(crate::palette::row_hover())))
                            .focus_visible(|row| row.bg(rgb(crate::palette::row_hover())))
                            .on_click({
                                let apply = apply.clone();
                                move |_, window, cx| {
                                    if let Some(menu) = &clicked {
                                        menu.focus_first(window, cx);
                                    } else {
                                        apply(item.action, window, cx);
                                    }
                                }
                            })
                    })
                    .when(!item.enabled, |row| {
                        row.opacity(0.5)
                            .a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                            .when_some(item.disabled_hint, |row, hint| {
                                row.tooltip(move |w, cx| Tooltip::new(hint).build(w, cx))
                            })
                    })
                    .when(!matches!(self.layout, MenuLayout::Context), |row| {
                        row.child(
                            svg()
                                .path(format!("icons/{}.svg", item.icon))
                                .size(icon_size)
                                .text_color(color),
                        )
                    })
                    .child(div().min_w_0().truncate().child(item.label))
                    .when_some(parent, |row, menu| {
                        row.child(div().flex_1())
                            .child(
                                svg()
                                    .path("icons/chevron-right.svg")
                                    .size(px(14.))
                                    .text_color(color),
                            )
                            .when(menu.open.get(), |row| {
                                row.child(menu.render(
                                    id,
                                    submenu_label,
                                    item.enabled,
                                    apply.clone(),
                                ))
                            })
                    });
                separator.into_iter().chain([row.into_any_element()])
            }));

        deferred(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id((id, 0u32))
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
                        .position(
                            self.origin
                                + point(if align_right { -width } else { px(0.) }, px(offset)),
                        )
                        .snap_to_window_with_margin(px(6.))
                        .child(menu),
                ),
        )
        .with_priority(gpui_kit::base::POPUP_PRIORITY)
        .into_any_element()
    }
}
