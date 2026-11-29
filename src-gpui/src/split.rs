//! The same five-pixel separators, percentage bounds and key steps as WorkbenchSplit.tsx.
use anyhow::{Context as _, Result};
use gpui_kit::{prelude::*, *};
use rusqlite::{Connection, OptionalExtension};
use std::{collections::HashMap, path::Path, sync::mpsc, thread};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Divider {
    History,
    Files,
    Navigator,
    ChangesFiles,
}

impl Divider {
    fn key(self) -> &'static str {
        match self {
            Self::History => "history-details",
            Self::Files => "history-files",
            Self::Navigator => "navigator",
            Self::ChangesFiles => "changes-files",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::History => "Resize history and details",
            Self::Files | Self::ChangesFiles => "Resize file list",
            Self::Navigator => "Resize sidebar",
        }
    }
    fn limits(self) -> (f32, f32, f32) {
        match self {
            Self::History => (22., 42., 72.),
            Self::Files => (16., 24., 48.),
            Self::Navigator => (15., 19., 32.),
            Self::ChangesFiles => (28., 36., 58.),
        }
    }
    fn horizontal(self) -> bool {
        self != Self::History
    }
    fn default(self) -> f32 {
        self.limits().1
    }
    fn clamp(self, value: f32) -> f32 {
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

struct Writer {
    sender: Option<mpsc::Sender<(Divider, f32)>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
pub struct Layout {
    ratios: HashMap<Divider, f32>,
    pub sidebar_hidden: bool,
    pub focused: bool,
    writer: Option<Writer>,
}

impl Layout {
    pub fn load() -> Result<Self> {
        let dir = dirs::config_local_dir()
            .context("Locate preview preferences")?
            .join("GitWave-GPUI-Preview");
        std::fs::create_dir_all(&dir)?;
        Self::open(&dir.join("layout.db"))
    }

    fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS splits(name TEXT PRIMARY KEY, ratio REAL NOT NULL)",
        )?;
        let read = |id: Divider| -> rusqlite::Result<f32> {
            let value: Option<f32> = db
                .query_row("SELECT ratio FROM splits WHERE name=?1", [id.key()], |r| {
                    r.get(0)
                })
                .optional()?;
            Ok(value.map_or(id.default(), |v| id.clamp(v)))
        };
        let mut ratios = HashMap::new();
        for id in [
            Divider::History,
            Divider::Files,
            Divider::Navigator,
            Divider::ChangesFiles,
        ] {
            ratios.insert(id, read(id)?);
        }
        let (sender, updates) = mpsc::channel::<(Divider, f32)>();
        let worker = thread::Builder::new()
            .name("preview layout preferences".into())
            .spawn(move || {
                while let Ok(first) = updates.recv() {
                    let mut latest = HashMap::from([first]);
                    latest.extend(updates.try_iter());
                    for (id, value) in latest {
                        let result = db.execute(
                            "INSERT INTO splits(name,ratio) VALUES(?1,?2)
                             ON CONFLICT(name) DO UPDATE SET ratio=excluded.ratio",
                            (id.key(), value),
                        );
                        if let Err(error) = result {
                            eprintln!("Save preview divider: {error}");
                        }
                    }
                }
            })?;
        Ok(Self {
            ratios,
            writer: Some(Writer {
                sender: Some(sender),
                worker: Some(worker),
            }),
            ..Self::default()
        })
    }

    fn ratio(&self, id: Divider) -> f32 {
        self.ratios
            .get(&id)
            .copied()
            .unwrap_or_else(|| id.default())
    }
    fn set(&mut self, id: Divider, ratio: f32, cx: &mut Context<Self>) {
        let value = id.clamp(ratio);
        if value == self.ratio(id) {
            return;
        }
        self.ratios.insert(id, value);
        if let Some(sender) = self.writer.as_ref().and_then(|w| w.sender.as_ref()) {
            let _ = sender.send((id, value));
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
        .border_color(rgb(0xdbdbdd))
        .bg(rgb(0xececee))
        .hover(|d| d.bg(rgb(0x0485f7)))
        .focus_visible(|d| d.bg(rgb(0x0485f7)).border_color(rgb(0x0485f7)))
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
    use super::{Divider, Layout};
    #[test]
    fn keys_and_limits_match_the_two_workbench_axes() {
        assert_eq!(Divider::Files.keypress("right", true, 44.), Some(48.));
        assert_eq!(Divider::History.keypress("up", false, 23.), Some(22.));
        assert_eq!(Divider::History.keypress("right", true, 42.), None);
        assert_eq!(Divider::History.keypress("home", false, 72.), Some(42.));
        assert_eq!(Divider::Files.keypress("end", false, 24.), Some(48.));
    }
    #[test]
    fn saved_ratios_survive_a_restart_and_invalid_sizes_are_clamped() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("layout.db");
        let state = Layout::open(&path).unwrap();
        let sender = state.writer.as_ref().unwrap().sender.as_ref().unwrap();
        sender.send((Divider::Files, 35.)).unwrap();
        sender.send((Divider::History, 100.)).unwrap();
        drop(state);
        let next = Layout::open(&path).unwrap();
        assert_eq!(next.ratio(Divider::Files), 35.);
        assert_eq!(next.ratio(Divider::History), 72.);
    }
}
