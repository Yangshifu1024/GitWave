//! Application-wide settings for the native preview.
use crate::{auto_refresh, history::icon, locale, ui};
use gitwave_core::{
    application::use_cases::{AppContext, get_proxy_settings, set_proxy_settings},
    domain::{
        app_settings::{ProxyMode, ProxySettings},
        error::AppError,
    },
};
use gpui_kit::{
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::*,
    *,
};
use std::time::Duration;

actions!(settings, [Open]);

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        if cfg!(target_os = "macos") {
            "cmd-,"
        } else {
            "ctrl-,"
        },
        Open,
        None,
    )]);
}

pub(crate) fn file_menu(focus: &FocusHandle) -> impl IntoElement + use<> {
    let focus = focus.clone();
    Button::new("file-application-menu")
        .small()
        .ghost()
        .track_focus(&focus)
        .label(locale::menu("menus.file"))
        .dropdown_menu(move |menu, _, _| {
            menu.action_context(focus.clone()).item(
                PopupMenuItem::new(locale::menu("file.settings.label")).action(Box::new(Open)),
            )
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Network,
}

fn text(key: &str) -> &'static str {
    locale::settings(key)
}

pub(crate) fn open(
    core: AppContext,
    auto_refresh: Entity<auto_refresh::State>,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let input =
        cx.new(|cx| InputState::new(window, cx).placeholder(text("network.manualUrlPlaceholder")));
    let read_core = core.clone();
    let interval_minutes = auto_refresh.read(cx).current.minutes;
    let interval = cx.new(|cx| {
        let mut input = InputState::new(window, cx);
        input.set_value(interval_minutes.to_string(), window, cx);
        input
    });
    let load = cx
        .background_executor()
        .spawn(async move { get_proxy_settings(&read_core) });
    let settings = cx.new(|cx| {
        cx.subscribe_in(
            &input,
            window,
            |view: &mut Settings, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    view.commit_url(window, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &interval,
            window,
            |view: &mut Settings, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    view.commit_interval(window, cx);
                }
            },
        )
        .detach();
        cx.observe_in(
            &auto_refresh,
            window,
            |view: &mut Settings, state, window, cx| {
                let minutes = state.read(cx).current.minutes;
                if view.interval_minutes != minutes {
                    view.interval_minutes = minutes;
                    view.interval.update(cx, |input, cx| {
                        input.set_value(minutes.to_string(), window, cx)
                    });
                }
                cx.notify();
            },
        )
        .detach();
        Settings {
            core,
            auto_refresh,
            interval,
            interval_minutes,
            section: Section::General,
            proxy: ProxySettings::default(),
            input,
            error: None,
            loading: true,
            closing: false,
            close_on_success: false,
            queued_mode: None,
            write: None,
            saved: None,
        }
    });
    settings.update(cx, |_, cx| {
        cx.spawn_in(window, async move |view, cx| {
            let result = load.await;
            _ = view.update_in(cx, |view, window, cx| {
                view.loading = false;
                match result {
                    Ok(proxy) => view.update_proxy(proxy, window, cx),
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    });
    window.open_dialog(cx, move |dialog, window, _| {
        let cancel = settings.clone();
        ui::dialog_surface(
            dialog
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |view, _| {
                        if view.write.is_some() {
                            view.close_on_success = true;
                            false
                        } else {
                            view.closing = true;
                            true
                        }
                    })
                })
                .overlay_closable(true),
            window,
            text("title"),
            0.9,
            800.,
            settings.clone(),
        )
    });
}

struct Settings {
    core: AppContext,
    auto_refresh: Entity<auto_refresh::State>,
    interval: Entity<InputState>,
    interval_minutes: u32,
    section: Section,
    proxy: ProxySettings,
    input: Entity<InputState>,
    error: Option<AppError>,
    loading: bool,
    closing: bool,
    close_on_success: bool,
    queued_mode: Option<ProxyMode>,
    write: Option<Task<()>>,
    saved: Option<Task<()>>,
}

impl Settings {
    fn commit_interval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing || !self.auto_refresh.read(cx).current.enabled {
            return;
        }
        let minutes = auto_refresh::minutes(&self.interval.read(cx).value());
        self.interval.update(cx, |input, cx| {
            input.set_value(minutes.to_string(), window, cx)
        });
        self.auto_refresh.update(cx, |state, cx| {
            state.change(
                auto_refresh::Preference {
                    minutes,
                    ..state.current
                },
                cx,
            );
        });
    }

    fn general(&self, cx: &Context<Self>) -> impl IntoElement {
        let state = self.auto_refresh.read(cx);
        let enabled = state.current.enabled;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_heading(text("general.autoRefresh")))
                    .child(ui::checkbox(
                        "auto-refresh-toggle",
                        text("general.autoRefreshCheckbox"),
                        enabled,
                        cx.listener(|view, enabled: &bool, _, cx| {
                            view.auto_refresh.update(cx, |state, cx| {
                                state.change(
                                    auto_refresh::Preference {
                                        enabled: *enabled,
                                        ..state.current
                                    },
                                    cx,
                                );
                            });
                        }),
                    ))
                    .child(hint_text(text("general.autoRefreshHint")))
                    .child(
                        div()
                            .w(px(160.))
                            .child(hint_text(text("general.autoRefreshIntervalLabel"))),
                    )
                    .child(
                        Input::new(&self.interval)
                            .aria_label(text("general.autoRefreshIntervalLabel"))
                            .w(px(160.))
                            .disabled(!enabled),
                    )
                    .child(hint_text(text("general.autoRefreshIntervalHint")))
                    .when_some(state.error.as_ref(), |section, error| {
                        section.child(
                            div()
                                .id("auto-refresh-error")
                                .role(Role::Alert)
                                .text_color(rgb(0xc23d43))
                                .child(locale::app_error(error)),
                        )
                    }),
            )
            .child(hint_text(
                serde_json::from_str::<serde_json::Value>(include_str!(
                    "../../src-tauri/tauri.conf.json"
                ))
                .expect("bundled Tauri version")["version"]
                    .as_str()
                    .map(|version| format!("v{version}"))
                    .unwrap_or_default(),
            ))
    }

    fn commit_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.loading || self.proxy.mode != ProxyMode::Manual {
            return;
        }
        if let Some(proxy) = self.changed_manual_proxy(cx) {
            self.save(proxy, window, cx);
        }
    }

    fn changed_manual_proxy(&self, cx: &App) -> Option<ProxySettings> {
        let raw = self.input.read(cx).value();
        let url = raw.trim_matches(locale::web_whitespace);
        (self.proxy.manual_url.as_deref().unwrap_or_default() != url).then(|| ProxySettings {
            mode: ProxyMode::Manual,
            manual_url: (!url.is_empty()).then(|| url.to_owned()),
        })
    }

    fn choose_mode(&mut self, mode: ProxyMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.write.is_some() {
            self.queued_mode = Some(mode);
            return;
        }
        if self.proxy.mode == ProxyMode::Manual
            && mode != ProxyMode::Manual
            && let Some(proxy) = self.changed_manual_proxy(cx)
        {
            self.queued_mode = Some(mode);
            self.save(proxy, window, cx);
            return;
        }
        self.save(
            ProxySettings {
                mode,
                ..self.proxy.clone()
            },
            window,
            cx,
        );
    }

    fn update_proxy(&mut self, proxy: ProxySettings, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(proxy.manual_url.as_deref().unwrap_or_default(), window, cx);
        });
        self.proxy = proxy;
    }

    fn save(&mut self, proxy: ProxySettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.write.is_some() || proxy == self.proxy {
            return;
        }
        self.error = None;
        self.saved = None;
        let core = self.core.clone();
        let task = cx
            .background_executor()
            .spawn(async move { set_proxy_settings(&core, proxy) });
        self.write = Some(cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            _ = view.update_in(cx, |view, window, cx| {
                view.write = None;
                let succeeded = result.is_ok();
                match result {
                    Ok(proxy) => {
                        view.update_proxy(proxy, window, cx);
                        view.saved = Some(cx.spawn(async |view, cx| {
                            cx.background_executor().timer(Duration::from_secs(2)).await;
                            _ = view.update(cx, |view, cx| {
                                view.saved = None;
                                cx.notify();
                            });
                        }));
                    }
                    Err(error) => view.error = Some(error),
                }
                if let Some(mode) = view.queued_mode.take() {
                    view.save(
                        ProxySettings {
                            mode,
                            ..view.proxy.clone()
                        },
                        window,
                        cx,
                    );
                }
                if view.write.is_none() && std::mem::take(&mut view.close_on_success) && succeeded {
                    view.closing = true;
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn network(&self, cx: &Context<Self>) -> impl IntoElement {
        let options = [
            (ProxyMode::System, "network.modeSystem", "globe"),
            (ProxyMode::Manual, "network.modeManual", "settings-2"),
            (ProxyMode::Off, "network.modeOff", "monitor"),
        ];
        let hint = match self.proxy.mode {
            ProxyMode::System => "network.modeSystemHint",
            ProxyMode::Manual => "network.modeManualHint",
            ProxyMode::Off => "network.modeOffHint",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_heading(text("network.proxy")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .children(options.into_iter().enumerate().map(
                        |(index, (mode, label, glyph))| {
                            let selected = self.proxy.mode == mode;
                            gpui_kit::base::Button::new(("proxy-mode", index))
                                .disabled(self.loading)
                                .role(Role::RadioButton)
                                .accessibility_label(text(label))
                                .flex_1()
                                .min_h(px(62.))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_1()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(if selected { 0x0088ff } else { 0xdbdbdd }))
                                .bg(rgb(if selected { 0xe0edf9 } else { 0xeaeaea }))
                                .child(icon(glyph, 18.))
                                .child(text(label))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.choose_mode(mode, window, cx);
                                }))
                        },
                    )),
            )
            .child(hint_text(text(hint)))
            .when(self.proxy.mode == ProxyMode::Manual, |section| {
                section
                    .child(div().text_size(px(12.)).child(text("network.manualUrl")))
                    .child(
                        Input::new(&self.input)
                            .aria_label(text("network.manualUrl"))
                            .disabled(self.write.is_some()),
                    )
                    .child(hint_text(text("network.loopbackHint")))
            })
            .when_some(self.error.as_ref(), |section, error| {
                section.child(
                    div()
                        .id("proxy-settings-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(locale::app_error(error)),
                )
            })
            .when(self.saved.is_some(), |section| {
                section.child(hint_text(text("network.saved")))
            })
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sections = [
            (Section::General, "sections.general", "settings-2"),
            (Section::Network, "sections.network", "globe"),
        ];
        div()
            .flex()
            .h(window.viewport_size().height * 0.6)
            .child(
                div()
                    .w(px(176.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pr_2()
                    .border_r_1()
                    .border_color(rgb(0xdbdbdd))
                    .children(sections.into_iter().enumerate().map(
                        |(index, (section, label, glyph))| {
                            gpui_kit::base::Button::new(("settings-section", index))
                                .disabled(self.write.is_some())
                                .accessibility_label(text(label))
                                .w_full()
                                .h(px(40.))
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded(px(6.))
                                .when(self.section == section, |button| {
                                    button.bg(rgb(0xe0edf9)).text_color(rgb(0x006ec9))
                                })
                                .hover(|button| button.bg(rgb(0xe0edf9)))
                                .child(icon(glyph, 15.))
                                .child(text(label))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.section = section;
                                    cx.notify();
                                }))
                        },
                    )),
            )
            .child(
                div()
                    .id("settings-content")
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .pl_5()
                    .child(match self.section {
                        Section::General => self.general(cx).into_any_element(),
                        Section::Network => self.network(cx).into_any_element(),
                    }),
            )
    }
}

fn section_heading(text: &'static str) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(0x535359))
        .child(text)
}

fn hint_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(0x535359))
        .child(text.into())
}
