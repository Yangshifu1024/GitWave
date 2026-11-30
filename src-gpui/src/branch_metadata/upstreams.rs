//! The tracking picker uses the original trigger and listbox geometry.
use crate::locale;
use gpui_kit::{
    base::{DeferredPopover, ElementExt, GlobalState, Placement, Positioner, Select},
    prelude::*,
    *,
};
use std::time::{Duration, Instant};

const OPTIONS_CONTEXT: &str = "GitWaveTrackingOptions";

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", Unbind("root::Tab".into()), Some(OPTIONS_CONTEXT)),
        KeyBinding::new(
            "shift-tab",
            Unbind("root::TabPrev".into()),
            Some(OPTIONS_CONTEXT),
        ),
    ]);
}

#[derive(Clone)]
pub(crate) enum Choice {
    Keep,
    Clear,
    Remote(String),
}

pub(super) struct Upstreams {
    options: Vec<String>,
    selected: Option<usize>,
    keep_current: bool,
    cursor: Option<usize>,
    typed: String,
    last_typed: Option<Instant>,
    trigger: FocusHandle,
    list: FocusHandle,
    scroll: ScrollHandle,
    bounds: Bounds<Pixels>,
    popup: Option<DeferredPopover>,
    disabled: bool,
}

impl Upstreams {
    pub fn new(
        remotes: impl Iterator<Item = String>,
        upstream: Option<&str>,
        is_remote: bool,
        cx: &mut App,
    ) -> Self {
        let options: Vec<_> = std::iter::once(locale::branches("tracking.none").into())
            .chain(remotes)
            .collect();
        let selected = match upstream {
            Some(name) => options.iter().position(|option| option == name),
            None => Some(0),
        };
        Self {
            options,
            selected,
            keep_current: upstream.is_some() && (!is_remote || selected.is_none()),
            cursor: None,
            typed: String::new(),
            last_typed: None,
            trigger: cx.focus_handle(),
            list: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            bounds: Bounds::default(),
            popup: None,
            disabled: false,
        }
    }

    pub fn choice(&self) -> Choice {
        match (self.keep_current, self.selected) {
            (true, _) | (_, None) => Choice::Keep,
            (_, Some(0)) => Choice::Clear,
            (_, Some(index)) => Choice::Remote(self.options[index].clone()),
        }
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open && !self.disabled {
            self.popup = Some(GlobalState::register_deferred_popover(cx));
            self.cursor = None;
            self.typed.clear();
            self.last_typed = None;
            self.list.focus(window, cx);
            self.scroll.scroll_to_item(self.selected.unwrap_or(0));
        } else {
            self.popup = None;
            self.trigger.focus(window, cx);
        }
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(index);
        self.keep_current = false;
        self.set_open(false, window, cx);
    }

    fn move_cursor(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.cursor.or(self.selected);
        let last = self.options.len() - 1;
        let next = match event.keystroke.key.as_str() {
            "down" => current.map_or(0, |index| (index + 1).min(last)),
            "up" => current.map_or(last, |index| index.saturating_sub(1)),
            "home" => 0,
            "end" => last,
            "tab" => {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            _ => match Self::letter(event).and_then(|input| self.match_prefix(input, current)) {
                Some(index) => index,
                None => return,
            },
        };
        self.cursor = Some(next);
        self.scroll.scroll_to_item(next);
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn trigger_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        if event.keystroke.key == "space" && self.search_is_active() {
            let current = self.cursor.or(self.selected);
            if let Some(index) = self.match_prefix(" ", current) {
                if self.popup.is_some() {
                    self.cursor = Some(index);
                    self.scroll.scroll_to_item(index);
                    cx.notify();
                } else {
                    self.select(index, window, cx);
                }
            }
        } else if self.popup.is_none() && self.trigger.is_focused(window) {
            let last = self.options.len() - 1;
            let index = match event.keystroke.key.as_str() {
                "left" => self.selected.map_or(0, |index| index.saturating_sub(1)),
                "right" => self.selected.map_or(0, |index| (index + 1).min(last)),
                _ => match Self::letter(event)
                    .and_then(|input| self.match_prefix(input, self.selected))
                {
                    Some(index) => index,
                    None => return,
                },
            };
            self.select(index, window, cx);
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn letter(event: &KeyDownEvent) -> Option<&str> {
        let key = &event.keystroke;
        let input = key.key_char.as_deref().unwrap_or(&key.key);
        (!key.modifiers.control
            && !key.modifiers.platform
            && !key.modifiers.alt
            && key.key != "space"
            && input.chars().count() == 1)
            .then_some(input)
    }

    fn search_is_active(&self) -> bool {
        !self.typed.is_empty()
            && self
                .last_typed
                .is_some_and(|last| last.elapsed() < Duration::from_secs(1))
    }

    fn match_prefix(&mut self, input: &str, current: Option<usize>) -> Option<usize> {
        if !self.search_is_active() {
            self.typed.clear();
        }
        self.last_typed = Some(Instant::now());
        self.typed.push_str(input);
        let query: Vec<_> = self.typed.encode_utf16().collect();
        let start = current.unwrap_or(0);
        let found = (start..self.options.len())
            .chain(0..start)
            .find(|&index| locale::matches_search_prefix(&self.options[index], &query));
        if found.is_none() {
            self.typed.clear();
        }
        found
    }

    fn dismiss_outside(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.prevent_default();
        cx.stop_propagation();
        self.set_open(false, window, cx);
    }
}

impl Render for Upstreams {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.popup.is_some();
        let label = self.selected.map_or_else(
            || locale::label("Select an item", "选择一个项目").to_owned(),
            |index| self.options[index].clone(),
        );
        let focused = self.trigger.is_focused(window);
        let border = rgb(if focused {
            crate::palette::accent()
        } else {
            crate::palette::border_default()
        });
        let select = Select::new("tracking-upstream")
            .open(open)
            .accessibility_label(locale::branches("tracking.aria"))
            .accessibility_value(label.clone())
            .disabled(self.disabled)
            .focus_handle(&self.trigger)
            .content_focus_handle(&self.list)
            .on_open_change({
                let picker = cx.weak_entity();
                move |open, window, cx| {
                    _ = picker.update(cx, |state, cx| state.set_open(open, window, cx));
                }
            })
            .on_confirm({
                let picker = cx.weak_entity();
                move |window, cx| {
                    window.defer(cx, {
                        let picker = picker.clone();
                        move |window, cx| {
                            _ = picker.update(cx, |state, cx| {
                                if state.popup.is_some() {
                                    if let Some(index) = state.cursor.or(state.selected) {
                                        state.select(index, window, cx);
                                    } else {
                                        state.set_open(false, window, cx);
                                    }
                                }
                            });
                        }
                    })
                }
            })
            .child(
                div()
                    .id("tracking-upstream-trigger")
                    .h(px(36.))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .bg(rgb(crate::palette::elevated()))
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(2.), hsla(0., 0., 0., 0.1)).blur_radius(px(5.)),
                    ])
                    .text_size(px(14.))
                    .when(!self.disabled, |trigger| {
                        trigger
                            .cursor_pointer()
                            .on_click(cx.listener(|state, _, window, cx| {
                                state.set_open(state.popup.is_none(), window, cx);
                            }))
                    })
                    .when(self.disabled, |trigger| trigger.opacity(0.5))
                    .on_prepaint({
                        let picker = cx.weak_entity();
                        move |bounds, _, cx| {
                            _ = picker.update(cx, |state, _| state.bounds = bounds);
                        }
                    })
                    .child(div().truncate().child(label))
                    .child(crate::history::icon(
                        if open { "chevron-up" } else { "chevron-down" },
                        12.,
                    )),
            )
            .when(open, |select| {
                select
                    .child(
                        deferred(
                            anchored().position(point(px(0.), px(0.))).child(
                                div()
                                    .id("tracking-options-backdrop")
                                    .w(window.viewport_size().width)
                                    .h(window.viewport_size().height)
                                    .occlude()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::dismiss_outside),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(Self::dismiss_outside),
                                    ),
                            ),
                        )
                        .with_priority(gpui_kit::base::POPUP_PRIORITY),
                    )
                    .child(self.render_popup(window, cx))
            });
        div()
            .capture_key_down(cx.listener(Self::trigger_key))
            .child(select)
    }
}

impl Upstreams {
    fn render_popup(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let bounds = self.bounds;
        let viewport = window.viewport_size();
        let space_below = viewport.height - bounds.bottom() - px(16.);
        let space_above = bounds.top() - px(16.);
        let menu_height = px((self.options.len().min(8) as f32) * 40. + 8.);
        let (placement, space) = if space_below >= menu_height || space_below >= space_above {
            (Placement::Bottom, space_below)
        } else {
            (Placement::Top, space_above)
        };
        let list = div()
            .id("tracking-upstream-options")
            .key_context(OPTIONS_CONTEXT)
            .role(Role::ListBox)
            .aria_label(locale::branches("tracking.aria"))
            .track_focus(&self.list)
            .tab_stop(false)
            .occlude()
            .w(bounds.size.width)
            .max_h(menu_height.min(space))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .p_1()
            .rounded(px(24.))
            .bg(rgb(crate::palette::elevated()))
            .shadow_lg()
            .on_key_down(cx.listener(Self::move_cursor))
            .children(self.options.iter().enumerate().map(|(index, name)| {
                div()
                    .id(("tracking-upstream-option", index))
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(self.selected == Some(index))
                    .when(self.cursor == Some(index), |row| {
                        row.aria_active_descendant()
                            .bg(rgb(crate::palette::row_hover()))
                    })
                    .h(px(40.))
                    .px_3()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(14.))
                    .hover(|row| row.bg(rgb(crate::palette::row_hover())))
                    .child(div().truncate().child(name.clone()))
                    .on_click(
                        cx.listener(move |state, _, window, cx| state.select(index, window, cx)),
                    )
                    .on_a11y_action(AccessibleAction::Click, {
                        let picker = cx.weak_entity();
                        move |_, window, cx| {
                            _ = picker.update(cx, |state, cx| state.select(index, window, cx));
                        }
                    })
            }));
        deferred(
            Positioner::side(bounds)
                .placement(placement)
                .offset(px(8.))
                .margin(px(8.))
                .child(list),
        )
        .with_priority(gpui_kit::base::POPUP_PRIORITY)
    }
}
