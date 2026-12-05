use std::time::{Duration, Instant};

use gitwave_core::application::{AppContext, desktop_preferences::LAYOUT_KEY};
use nsh_base::{ResizeHandleContext, ResizeHandleState, resizable_panel, resizable_panel_group};
use nsh_core::{geometry::Axis, keymap::Keystroke, prelude::*, t};

pub(crate) const TITLE_BAR_HEIGHT: f32 = 42.0;

pub(crate) use gitwave_core::application::desktop_preferences::{
    LayoutDivider as Divider, LayoutRatios as Ratios,
};

fn axis(divider: Divider) -> Axis {
    match divider {
        Divider::History | Divider::ChangesEditor => Axis::Vertical,
        _ => Axis::Horizontal,
    }
}

fn label(divider: Divider) -> &'static str {
    match divider {
        Divider::Navigator => "Resize navigator",
        Divider::History => "Resize history and details",
        Divider::HistoryFiles | Divider::ChangesFiles => "Resize file list",
        Divider::ChangesEditor => "Resize commit composer",
    }
}

fn keyboard_ratio(divider: Divider, event: &KeyEvent, current: f32) -> Option<f32> {
    let step = if event.modifiers.shift { 0.10 } else { 0.02 };
    let value = match (axis(divider), event.key.as_ref()) {
        (_, "Home") => divider.limits().1,
        (_, "End") => divider.limits().2,
        (Axis::Horizontal, "ArrowLeft") | (Axis::Vertical, "ArrowUp") => current - step,
        (Axis::Horizontal, "ArrowRight") | (Axis::Vertical, "ArrowDown") => current + step,
        _ => return None,
    };
    Some(divider.clamp(value))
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
        crate::chrome::layout_toggle()
            .h(px(28.0))
            .px_2p5()
            .items_center()
            .justify_center()
            .selected(move || !self.navigator_visible.get())
            .accessibility_label(|| Some(t!("app.workbench.toggleSidebar").into()))
            .child(crate::chrome::icon(crate::chrome::glyph::NAVIGATOR, 14.0))
            .on_press(move || self.toggle_navigator())
    }

    pub(crate) fn focus_button(self, available: impl Fn() -> bool + 'static) -> impl IntoElement {
        crate::chrome::layout_toggle()
            .h(px(28.0))
            .px_2p5()
            .items_center()
            .justify_center()
            .selected(self.focused)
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
        self.ratios.update(|ratios| ratios.set(divider, ratio));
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
                        .set_app_setting(LAYOUT_KEY, &json)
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
        let first_max = move || {
            let length = available();
            match divider {
                Divider::ChangesEditor if self.focused.get() => length,
                // Keep room for the composer controls and a usable message field
                // even when a previously saved ratio is applied to a small window.
                Divider::ChangesEditor => (length - 96.0).max(length * min).min(length * max),
                _ => length * max,
            }
        };
        let axis = axis(divider);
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
                    .handle_class("bg-workbench-divider group-hover:bg-workbench-outline group-active:bg-workbench-outline")
                    .handle_accessibility_label(label(divider))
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
                            .label(label(divider))
                            .element_ref(&focus)
                            .app_class("focus:bg-ring")
                            .capture_keys(capture.clone())
                            .on_key_down(move |event: &KeyEvent| {
                                let length = available();
                                if !event.default_prevented || length <= 0.0 {
                                    return;
                                }
                                let upper = first_max() / length;
                                if let Some(value) = keyboard_ratio(
                                    divider,
                                    event,
                                    self.ratios.get_untracked().get(divider).min(upper),
                                ) {
                                    self.resize(divider, value.min(upper));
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
                            .size(move || px((available() * ratio()).min(first_max())))
                            .min_size(move || px(available() * min))
                            .max_size(move || Some(px(first_max())))
                            .child(first),
                    )
                    .child(
                        resizable_panel()
                            .visible(move || {
                                !matches!(divider, Divider::ChangesEditor) || !self.focused.get()
                            })
                            .min_size(move || px(available() - first_max()))
                            .child(second),
                    ),
            )
    }
}
