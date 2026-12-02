//! The same five-pixel separators, percentage bounds and key steps as WorkbenchSplit.tsx.
use crate::preferences::Preferences;
use gpui_kit::{prelude::*, *};
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Divider {
    History,
    Files,
    Navigator,
    ChangesFiles,
    ChangesEditor,
}

impl Divider {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::History => "history-details",
            Self::Files => "history-files",
            Self::Navigator => "navigator",
            Self::ChangesFiles => "changes-files",
            Self::ChangesEditor => "changes-editor",
        }
    }
    pub(crate) fn all() -> [Self; 5] {
        [
            Self::History,
            Self::Files,
            Self::Navigator,
            Self::ChangesFiles,
            Self::ChangesEditor,
        ]
    }

    pub(crate) fn from_key(name: &str) -> Option<Self> {
        Self::all().into_iter().find(|id| id.key() == name)
    }
    fn label(self) -> &'static str {
        match self {
            Self::History => "Resize history and details",
            Self::Files | Self::ChangesFiles => "Resize file list",
            Self::Navigator => "Resize sidebar",
            Self::ChangesEditor => crate::locale::workbench("resizeComposer"),
        }
    }
    fn limits(self) -> (f32, f32, f32) {
        match self {
            Self::History => (22., 42., 72.),
            Self::Files => (16., 24., 48.),
            Self::Navigator => (15., 19., 32.),
            Self::ChangesFiles => (28., 36., 58.),
            Self::ChangesEditor => (25., 65., 80.),
        }
    }
    fn horizontal(self) -> bool {
        !matches!(self, Self::History | Self::ChangesEditor)
    }
    pub(crate) fn default(self) -> f32 {
        self.limits().1
    }
    pub(crate) fn clamp(self, value: f32) -> f32 {
        let (min, initial, max) = self.limits();
        if value.is_finite() {
            value.clamp(min, max)
        } else {
            initial
        }
    }
    fn keypress(self, key: &str, shift: bool, current: f32) -> Option<f32> {
        let step = if shift { 10. } else { 2. };
        let value = match (self.horizontal(), key) {
            (_, "home") => self.default(),
            (_, "end") => self.limits().2,
            (true, "left") | (false, "up") => current - step,
            (true, "right") | (false, "down") => current + step,
            _ => return None,
        };
        Some(self.clamp(value))
    }
}

#[derive(Default)]
pub struct Layout {
    pub prefs: Preferences,
    pub sidebar_hidden: bool,
    pub focused: bool,
}

impl Layout {
    fn ratio(&self, id: Divider) -> f32 {
        self.prefs.divider_ratio(id)
    }
    fn set(&mut self, id: Divider, ratio: f32, cx: &mut Context<Self>) {
        let value = id.clamp(ratio);
        if value == self.ratio(id) {
            return;
        }
        self.prefs.set_ratio(id, value);
        if id == Divider::ChangesFiles {
            self.prefs.sync_working_copy_ratio(value);
        }
        cx.notify();
    }
}

pub fn panes(
    id: Divider,
    layout: &Entity<Layout>,
    first: impl IntoElement,
    second: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let horizontal = id.horizontal();
    let (min, _, max) = id.limits();
    let ratio = layout.read(cx).ratio(id);
    let for_keys = layout.clone();
    let for_reset = layout.clone();
    let pressed = window.use_keyed_state(id.key(), cx, |_, _| false);
    let on_press = pressed.clone();
    let for_drag = layout.clone();
    let handle = div()
        .id(id.key())
        .focusable()
        .tab_stop(true)
        .role(Role::Splitter)
        .aria_label(id.label())
        .aria_numeric_value(ratio.round() as f64)
        .aria_min_numeric_value(min as f64)
        .aria_max_numeric_value(max as f64)
        .aria_orientation(if horizontal {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        })
        .flex_none()
        .border_1()
        .border_color(rgb(crate::palette::border()))
        .bg(rgb(crate::palette::canvas()))
        .hover(|d| d.bg(rgb(crate::palette::accent())))
        .focus_visible(|d| {
            d.bg(rgb(crate::palette::accent()))
                .border_color(rgb(crate::palette::accent()))
        })
        .map(|d| {
            if horizontal {
                d.h_full().w(px(5.)).cursor(CursorStyle::ResizeLeftRight)
            } else {
                d.w_full().h(px(5.)).cursor(CursorStyle::ResizeUpDown)
            }
        })
        .on_key_down(move |e, window, cx| {
            let old = for_keys.read(cx).ratio(id);
            if let Some(value) = id.keypress(&e.keystroke.key, e.keystroke.modifiers.shift, old) {
                for_keys.update(cx, |s, cx| s.set(id, value, cx));
                window.prevent_default();
                cx.stop_propagation();
            }
        })
        .capture_any_mouse_down(move |e, window, cx| {
            if e.button == MouseButton::Left {
                window.prevent_default();
                on_press.update(cx, |down, _| *down = true);
                if e.click_count == 2 {
                    for_reset.update(cx, |s, cx| s.set(id, id.default(), cx));
                }
            }
        });
    // Register against the whole window so a single move beyond the separator
    // updates it, even if the pointer crosses a sibling before the next frame.
    let movement = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let moved = pressed.clone();
            let released = pressed.clone();
            let layout = for_drag.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if !phase.capture() || !*moved.read(cx) {
                    return;
                }
                if !e.dragging() {
                    moved.update(cx, |down, _| *down = false);
                    return;
                }
                let (offset, length) = if horizontal {
                    (e.position.x - bounds.origin.x, bounds.size.width)
                } else {
                    (e.position.y - bounds.origin.y, bounds.size.height)
                };
                if length > px(0.) {
                    layout.update(cx, |s, cx| s.set(id, 100. * (offset / length), cx));
                }
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && e.button == MouseButton::Left && *released.read(cx) {
                    released.update(cx, |down, _| *down = false);
                }
            });
        },
    )
    .absolute()
    .inset_0();
    let pane = |weight| {
        div()
            .flex_basis(px(0.))
            .flex_grow(weight)
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
    };
    div()
        .size_full()
        .flex()
        .when(!horizontal, |d| d.flex_col())
        .relative()
        .child(movement)
        .child(pane(ratio).child(first))
        .child(handle)
        .child(pane(100. - ratio).child(second))
}

#[cfg(test)]
mod tests {
    use super::Divider;
    #[test]
    fn keys_and_limits_match_the_two_workbench_axes() {
        assert_eq!(Divider::Files.keypress("right", true, 44.), Some(48.));
        assert_eq!(Divider::History.keypress("up", false, 23.), Some(22.));
        assert_eq!(Divider::History.keypress("right", true, 42.), None);
        assert_eq!(Divider::History.keypress("home", false, 72.), Some(42.));
        assert_eq!(Divider::Files.keypress("end", false, 24.), Some(48.));
    }
}
