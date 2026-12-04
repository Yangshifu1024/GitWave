use std::time::{Duration, Instant};

use gitwave_core::{application::AppContext, infrastructure::persistence::AppSettingsRepository};
use nsh_base::{ResizeHandleContext, ResizeHandleState, resizable_panel, resizable_panel_group};
use nsh_core::{geometry::Axis, keymap::Keystroke, prelude::*, t};

pub(crate) const KEY: &str = "nsh.workbench_layout";

#[derive(Clone, Copy)]
pub(crate) enum Divider {
    Navigator,
    History,
    HistoryFiles,
    ChangesFiles,
    ChangesEditor,
}

impl Divider {
    fn limits(self) -> (f32, f32, f32) {
        match self {
            Self::Navigator => (0.15, 0.19, 0.32),
            Self::History => (0.22, 0.42, 0.72),
            Self::HistoryFiles => (0.16, 0.24, 0.48),
            Self::ChangesFiles => (0.28, 0.36, 0.58),
            Self::ChangesEditor => (0.25, 0.65, 0.80),
        }
    }

    fn axis(self) -> Axis {
        match self {
            Self::History | Self::ChangesEditor => Axis::Vertical,
            _ => Axis::Horizontal,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Navigator => "Resize navigator",
            Self::History => "Resize history and details",
            Self::HistoryFiles | Self::ChangesFiles => "Resize file list",
            Self::ChangesEditor => "Resize commit composer",
        }
    }

    fn clamp(self, ratio: f32) -> f32 {
        let (min, initial, max) = self.limits();
        if ratio.is_finite() {
            ratio.clamp(min, max)
        } else {
            initial
        }
    }

    fn keyboard_ratio(self, event: &KeyEvent, current: f32) -> Option<f32> {
        let step = if event.modifiers.shift { 0.10 } else { 0.02 };
        let value = match (self.axis(), event.key.as_ref()) {
            (_, "Home") => self.limits().1,
            (_, "End") => self.limits().2,
            (Axis::Horizontal, "ArrowLeft") | (Axis::Vertical, "ArrowUp") => current - step,
            (Axis::Horizontal, "ArrowRight") | (Axis::Vertical, "ArrowDown") => current + step,
            _ => return None,
        };
        Some(self.clamp(value))
    }
}

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(crate) struct Ratios {
    navigator: Option<f32>,
    history: Option<f32>,
    history_files: Option<f32>,
    changes_files: Option<f32>,
    changes_editor: Option<f32>,
}

impl Ratios {
    pub(crate) fn from_legacy(ratios: Vec<(String, f32)>) -> Option<Self> {
        let mut result = Self::default();
        for (name, percent) in ratios.into_iter().filter(|(_, value)| value.is_finite()) {
            let divider = match name.as_str() {
                "navigator" => Divider::Navigator,
                "history-details" => Divider::History,
                "history-files" => Divider::HistoryFiles,
                "changes-files" => Divider::ChangesFiles,
                "changes-editor" => Divider::ChangesEditor,
                _ => continue,
            };
            *result.entry(divider) = Some(divider.clamp(percent / 100.0));
        }
        (result != Self::default()).then_some(result)
    }

    pub(crate) fn load(context: &AppContext) -> gitwave_core::domain::error::Result<Self> {
        let storage = context
            .app_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(storage
            .get(KEY)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    fn get(mut self, divider: Divider) -> f32 {
        divider.clamp(self.entry(divider).unwrap_or(divider.limits().1))
    }

    fn entry(&mut self, divider: Divider) -> &mut Option<f32> {
        match divider {
            Divider::Navigator => &mut self.navigator,
            Divider::History => &mut self.history,
            Divider::HistoryFiles => &mut self.history_files,
            Divider::ChangesFiles => &mut self.changes_files,
            Divider::ChangesEditor => &mut self.changes_editor,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Layout {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    notice: Signal<SharedString>,
    ratios: Signal<Ratios>,
    writing: Signal<bool>,
    pub(crate) navigator_visible: Signal<bool>,
    pub(crate) focused: Signal<bool>,
}

impl Layout {
    pub(crate) fn new(context: Signal<Option<AppContext>>, notice: Signal<SharedString>) -> Self {
        Self {
            owner: Owner::current(),
            context,
            notice,
            ratios: signal(Ratios::default()),
            writing: signal(false),
            navigator_visible: signal(true),
            focused: signal(false),
        }
    }

    pub(crate) fn restore(self, ratios: Ratios) {
        self.ratios.set(ratios);
    }

    pub(crate) fn toggle_navigator(self) {
        self.navigator_visible
            .update(|visible| *visible = !*visible);
    }

    pub(crate) fn navigator_button(self) -> impl IntoElement {
        crate::chrome::title_action()
            .accessibility_label(|| Some(t!("app.workbench.toggleSidebar").into()))
            .child(crate::chrome::icon(crate::chrome::glyph::NAVIGATOR, 14.0))
            .on_press(move || self.toggle_navigator())
    }

    pub(crate) fn focus_button(self, available: impl Fn() -> bool + 'static) -> impl IntoElement {
        crate::chrome::title_action()
            .child(text(move || {
                if self.focused.get() {
                    t!("app.workbench.restore")
                } else {
                    t!("app.workbench.focus")
                }
            }))
            .disabled(move || !self.focused.get() && !available())
            .on_press(move || self.focused.update(|focused| *focused = !*focused))
    }

    fn resize(self, divider: Divider, ratio: f32) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        let ratio = divider.clamp(ratio);
        if (self.ratios.get_untracked().get(divider) - ratio).abs() < 0.0001 {
            return;
        }
        self.ratios
            .update(|ratios| *ratios.entry(divider) = Some(ratio));
        if self.writing.get_untracked() {
            return;
        }
        self.writing.set(true);
        crate::ui::spawn_for(self.owner, async move {
            loop {
                let ratios = self.ratios.get_untracked();
                let context = context.clone();
                let result = blocking(move || {
                    let json = serde_json::to_string(&ratios).map_err(|error| error.to_string())?;
                    context
                        .app_settings
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .set(KEY, &json)
                        .map_err(|error| error.to_string())
                })
                .await;
                if let Err(error) = result
                    .map_err(|error| error.to_string())
                    .and_then(|saved| saved)
                {
                    self.notice.set(error.into());
                }
                if self.ratios.get_untracked() == ratios {
                    self.writing.set(false);
                    break;
                }
            }
        });
    }

    pub(crate) fn panes(
        self,
        divider: Divider,
        first: impl IntoElement,
        second: impl IntoElement,
    ) -> impl IntoElement {
        let length = signal(px(0.0));
        let available = move || length.get().0;
        let ratio = move || self.ratios.get().get(divider);
        let (min, _, max) = divider.limits();
        let axis = divider.axis();
        let focus = element_ref();
        let pointer = stored((ResizeHandleState::Idle, None::<Instant>));
        let [back, forward, big_back, big_forward] = match axis {
            Axis::Horizontal => ["left", "right", "shift+left", "shift+right"],
            Axis::Vertical => ["up", "down", "shift+up", "shift+down"],
        };
        let capture = KeyCapture::keys(
            ["home", "end", back, forward, big_back, big_forward]
                .into_iter()
                .map(|key| Keystroke::parse(key, os()).expect("splitter key")),
        );
        view()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .on_layout(move |frame: &Bounds<Points>| {
                length.set(match axis {
                    Axis::Horizontal => frame.size.width,
                    Axis::Vertical => frame.size.height,
                });
            })
            .child(
                resizable_panel_group()
                    .axis(axis)
                    .handle_class("bg-border group-hover:bg-ring group-active:bg-ring")
                    .handle_accessibility_label(divider.label())
                    .render_handle(move |handle: &ResizeHandleContext| {
                        let next = handle.state;
                        // The NSH band owns pointer events. Its state tells the
                        // indicator when a press finished without a drag.
                        after_answer(move || {
                            let (previous, mut last_click) = pointer.with(|state| *state);
                            if next == ResizeHandleState::Dragging {
                                last_click = None;
                            } else if previous == ResizeHandleState::Pressed && !next.is_active() {
                                focus.focus();
                                let now = Instant::now();
                                if last_click.is_some_and(|then| {
                                    now.duration_since(then) <= Duration::from_millis(350)
                                }) {
                                    self.resize(divider, divider.limits().1);
                                    last_click = None;
                                } else {
                                    last_click = Some(now);
                                }
                            }
                            pointer.replace((next, last_click));
                        });
                        view()
                            .absolute()
                            .inset(px(-3.0))
                            .focusable(true)
                            .label(divider.label())
                            .element_ref(&focus)
                            .app_class("focus:bg-ring")
                            .capture_keys(capture.clone())
                            .on_key_down(move |event: &KeyEvent| {
                                if event.default_prevented
                                    && let Some(value) = divider.keyboard_ratio(
                                        event,
                                        self.ratios.get_untracked().get(divider),
                                    )
                                {
                                    self.resize(divider, value);
                                }
                            })
                    })
                    .on_resize(move |sizes: &Vec<Points>| {
                        if let [first, second] = sizes.as_slice() {
                            let total = first.0 + second.0;
                            if total > 0.0 {
                                self.resize(divider, first.0 / total);
                            }
                        }
                    })
                    .child(
                        resizable_panel()
                            .visible(move || match divider {
                                Divider::Navigator => self.navigator_visible.get(),
                                Divider::ChangesEditor => true,
                                Divider::History
                                | Divider::HistoryFiles
                                | Divider::ChangesFiles => !self.focused.get(),
                            })
                            .size(move || px(available() * ratio()))
                            .min_size(move || px(available() * min))
                            .max_size(move || Some(px(available() * max)))
                            .child(first),
                    )
                    .child(
                        resizable_panel()
                            .min_size(move || px(available() * (1.0 - max)))
                            .child(second),
                    ),
            )
    }
}
