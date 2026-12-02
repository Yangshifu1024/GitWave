//! Application-wide settings for the native preview.
use crate::{auto_refresh, history::icon, locale, ssh_keys, ui, update_check};
use gitwave_core::{
    application::use_cases::{
        AppContext, clear_ai_api_key, get_ai_key_status, get_proxy_settings, get_repo_ai_rules,
        get_workspace, probe_ollama, set_ai_api_key, set_proxy_settings, set_repo_ai_offline,
        update_workspace_settings,
    },
    domain::{
        app_settings::{ProxyMode, ProxySettings},
        error::AppError,
    },
};
use gpui_kit::{
    base::{Disableable, Toggle, ToggleGroup},
    component::{
        Sizable, WindowExt,
        button::Button,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{cell::Cell, time::Duration};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Network,
    Ssh,
    Ai,
}

pub(crate) enum Target {
    General(Option<(String, String)>),
    WorkspaceAi((String, String)),
}

fn text(key: &str) -> &'static str {
    locale::settings(key)
}

pub(crate) fn open(
    core: AppContext,
    auto_refresh: Entity<auto_refresh::State>,
    updates: Entity<update_check::State>,
    layout: Entity<crate::split::Layout>,
    target: Target,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let (section, workspace) = match target {
        Target::General(workspace) => (Section::General, workspace),
        Target::WorkspaceAi(workspace) => (Section::Ai, Some(workspace)),
    };
    let input =
        cx.new(|cx| InputState::new(window, cx).placeholder(text("network.manualUrlPlaceholder")));
    let read_core = core.clone();
    let ai_core = core.clone();
    let interval_minutes = auto_refresh.read(cx).current.minutes;
    let interval = cx.new(|cx| {
        let mut input = InputState::new(window, cx);
        input.set_value(interval_minutes.to_string(), window, cx);
        input
    });
    let load = cx
        .background_executor()
        .spawn(async move { get_proxy_settings(&read_core) });
    let model =
        cx.new(|cx| InputState::new(window, cx).placeholder(locale::ai("modelPlaceholder")));
    let ai_base =
        cx.new(|cx| InputState::new(window, cx).placeholder(locale::ai("baseUrlPlaceholder")));
    let ai_key = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(locale::ai("apiKey"))
            .masked(true)
    });
    let template_keys = [
        "templates.commitPlaceholder",
        "templates.conflictPlaceholder",
        "templates.prPlaceholder",
        "templates.reflogPlaceholder",
        "templates.healthPlaceholder",
    ];
    let ai_templates = template_keys
        .map(|key| cx.new(|cx| InputState::new(window, cx).placeholder(locale::ai(key))));
    let palette_chord = crate::preferences::stored_palette_chord(
        layout.read(cx).prefs.appearance("gitwave.palette-shortcut"),
    );
    let sans_name = layout
        .read(cx)
        .prefs
        .appearance("gitwave-font-sans")
        .unwrap_or("")
        .to_owned();
    let sans_size_value = layout
        .read(cx)
        .prefs
        .appearance("gitwave-font-sans-size")
        .unwrap_or("")
        .to_owned();
    let mono_name = layout
        .read(cx)
        .prefs
        .appearance("gitwave-font-mono")
        .unwrap_or("")
        .to_owned();
    let mono_size_value = layout
        .read(cx)
        .prefs
        .appearance("gitwave-font-mono-size")
        .unwrap_or("")
        .to_owned();
    let sans_font = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(text("appearance.uiFont"));
        input.set_value(sans_name, window, cx);
        input
    });
    let sans_size = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("16");
        input.set_value(sans_size_value, window, cx);
        input
    });
    let mono_font = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(text("appearance.monoFont"));
        input.set_value(mono_name, window, cx);
        input
    });
    let mono_size = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("12");
        input.set_value(mono_size_value, window, cx);
        input
    });
    let ssh = cx.new(|cx| ssh_keys::Panel::new(window, cx));
    ssh.update(cx, |panel, cx| panel.refresh(cx));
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
        for (field, key) in [
            (&sans_font, "gitwave-font-sans"),
            (&sans_size, "gitwave-font-sans-size"),
            (&mono_font, "gitwave-font-mono"),
            (&mono_size, "gitwave-font-mono-size"),
        ] {
            cx.subscribe_in(
                field,
                window,
                move |view: &mut Settings, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        view.commit_font(key, window, cx);
                    }
                },
            )
            .detach();
        }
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
        let focus = cx.focus_handle();
        cx.on_focus_in(&focus, window, Settings::present_pending_update)
            .detach();
        cx.observe_in(&updates, window, |view: &mut Settings, _, window, cx| {
            view.present_pending_update(window, cx);
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&model, window, |view: &mut Settings, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                view.mark_ai_dirty(cx);
            }
        })
        .detach();
        cx.subscribe_in(&ai_base, window, |view: &mut Settings, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                view.mark_ai_dirty(cx);
            }
        })
        .detach();
        cx.subscribe_in(&ai_key, window, |view: &mut Settings, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                view.mark_ai_dirty(cx);
            }
        })
        .detach();
        for template in &ai_templates {
            cx.subscribe_in(template, window, |view: &mut Settings, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    view.mark_ai_dirty(cx);
                }
            })
            .detach();
        }
        Settings {
            core,
            layout,
            palette_chord,
            sans_font,
            sans_size,
            mono_font,
            mono_size,
            auto_refresh,
            updates,
            focus,
            interval,
            interval_minutes,
            ssh,
            workspace_id: workspace.as_ref().map(|(id, _)| id.clone()),
            workspace_name: workspace
                .as_ref()
                .map(|(_, name)| name.clone())
                .unwrap_or_default(),
            ai_model: model,
            ai_base,
            ai_models: Vec::new(),
            ai_key,
            ai_has_key: false,
            ai_key_epoch: 0,
            ai_notice: None,
            ai_templates,
            failover: Vec::new(),
            ai_choice: None,
            ai_offline: false,
            ai_rules: None,
            repo_id: None,
            repo_label: String::new(),
            repo_offline: false,
            repo_error: None,
            repo_write: None,
            ai_loaded: workspace.is_none(),
            ai_error: None,
            ai_saved: false,
            ai_write: None,
            section,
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
    if let Some((id, _)) = workspace {
        let rules_core = ai_core.clone();
        let rules_id = id.clone();
        let load_ai = cx.background_executor().spawn(async move {
            let found = get_workspace(&ai_core, id);
            let rules = get_repo_ai_rules(&rules_core, &rules_id).ok().flatten();
            found.map(|found| (found, rules))
        });
        settings.update(cx, |_, cx| {
            cx.spawn_in(window, async move |view, cx| {
                let result = load_ai.await;
                _ = view.update_in(cx, |view, window, cx| {
                    match result {
                        Ok((found, rules)) => {
                            view.show_repo_policy(&found);
                            view.show_provider(found.settings, window, cx);
                            view.ai_rules = rules.filter(|text| !text.trim().is_empty());
                            view.ai_loaded = true;
                        }
                        Err(error) => view.ai_error = Some(locale::app_error(&error)),
                    }
                    cx.notify();
                });
            })
            .detach();
        });
    } else {
        drop(ai_core);
    }
    let initial_focus = settings.read(cx).focus.clone();
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            initial_focus.focus(window, cx);
        }
        let cancel = settings.clone();
        ui::dialog_surface(
            cx,
            dialog
                .on_ok(|_, _, cx| {
                    cx.propagate();
                    false
                })
                .on_cancel(move |_, window, cx| {
                    cancel.update(cx, |view, cx| {
                        if view
                            .ssh
                            .update(cx, |panel, cx| panel.dismiss_inline(window, cx))
                        {
                            return false;
                        }
                        if view.updates.read(cx).saving_preference() {
                            return false;
                        }
                        if view.write.is_some()
                            || view.ai_write.is_some()
                            || view.repo_write.is_some()
                        {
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

struct FailoverDraft {
    provider: &'static str,
    model: Entity<InputState>,
    base_url: Option<String>,
}

struct Settings {
    core: AppContext,
    layout: Entity<crate::split::Layout>,
    palette_chord: &'static str,
    sans_font: Entity<InputState>,
    sans_size: Entity<InputState>,
    mono_font: Entity<InputState>,
    mono_size: Entity<InputState>,
    auto_refresh: Entity<auto_refresh::State>,
    updates: Entity<update_check::State>,
    focus: FocusHandle,
    interval: Entity<InputState>,
    interval_minutes: u32,
    ssh: Entity<ssh_keys::Panel>,
    workspace_id: Option<String>,
    workspace_name: String,
    ai_model: Entity<InputState>,
    ai_base: Entity<InputState>,
    ai_models: Vec<String>,
    ai_key: Entity<InputState>,
    ai_has_key: bool,
    ai_key_epoch: u64,
    ai_notice: Option<String>,
    ai_templates: [Entity<InputState>; 5],
    failover: Vec<FailoverDraft>,
    ai_choice: Option<&'static str>,
    ai_offline: bool,
    ai_rules: Option<String>,
    repo_id: Option<String>,
    repo_label: String,
    repo_offline: bool,
    repo_error: Option<String>,
    repo_write: Option<Task<()>>,
    ai_loaded: bool,
    ai_error: Option<String>,
    ai_saved: bool,
    ai_write: Option<Task<()>>,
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
    fn present_pending_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closing
            && self.section == Section::General
            && self.write.is_none()
            && self.repo_write.is_none()
            && !self.updates.read(cx).saving_preference()
            && self.focus.contains_focused(window, cx)
        {
            update_check::present_pending(&self.updates, window, cx);
        }
    }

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
            .child(self.language_section(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(section_heading(text("general.autoRefresh")))
                    .child(ui::checkbox(
                        cx,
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
            .child(self.updates_section(cx))
            .child(section_heading(text("scoped.chord")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(self.chord_choice(0, "Mod+K", cx))
                    .child(self.chord_choice(1, "Mod+Shift+K", cx))
                    .child(self.chord_choice(2, "Mod+Alt+K", cx)),
            )
            .when(self.repo_id.is_some(), |section| {
                let forced = self.repo_offline;
                let busy = self.repo_write.is_some();
                section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(section_heading(format!(
                            "{} · {}",
                            text("scoped.offline"),
                            self.repo_label
                        )))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap_2()
                                .child(self.policy_choice(
                                    0,
                                    text("scoped.inherit"),
                                    !forced,
                                    false,
                                    busy,
                                    cx,
                                ))
                                .child(self.policy_choice(
                                    1,
                                    text("scoped.force"),
                                    forced,
                                    true,
                                    busy,
                                    cx,
                                )),
                        )
                        .child(hint_text(text(repo_policy_key(self.ai_offline, forced))))
                        .when_some(self.repo_error.clone(), |section, error| {
                            section.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(0xc23d43))
                                    .child(error),
                            )
                        }),
                )
            })
    }

    fn appearance(&self, cx: &Context<Self>) -> Div {
        let (theme, palette) = {
            let prefs = &self.layout.read(cx).prefs;
            (
                theme_choice(prefs.appearance("gitwave-theme")),
                palette_choice(prefs.appearance("gitwave-palette")),
            )
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_heading(text("appearance.theme")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(self.appearance_choice(
                        "theme",
                        0,
                        text("appearance.themeLight"),
                        theme == "light",
                        cx,
                    ))
                    .child(self.appearance_choice(
                        "theme",
                        1,
                        text("appearance.themeDark"),
                        theme == "dark",
                        cx,
                    ))
                    .child(self.appearance_choice(
                        "theme",
                        2,
                        text("appearance.themeSystem"),
                        theme == "system",
                        cx,
                    )),
            )
            .child(section_heading(text("appearance.colorPalette")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(self.appearance_choice(
                        "palette",
                        0,
                        "Native Blue",
                        palette == "native-blue",
                        cx,
                    ))
                    .child(self.appearance_choice(
                        "palette",
                        1,
                        "Tide Studio",
                        palette == "tide",
                        cx,
                    )),
            )
            .child(section_heading(text("appearance.fonts")))
            .child(self.font_row(text("appearance.uiFont"), &self.sans_font, &self.sans_size))
            .child(self.font_row(
                text("appearance.monoFont"),
                &self.mono_font,
                &self.mono_size,
            ))
    }

    fn font_row(
        &self,
        label: &'static str,
        name: &Entity<InputState>,
        size: &Entity<InputState>,
    ) -> Div {
        div()
            .flex()
            .items_end()
            .gap_2()
            .child(
                div()
                    .w(px(280.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(hint_text(label))
                    .child(Input::new(name).aria_label(label)),
            )
            .child(
                div()
                    .w(px(72.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(hint_text(text("appearance.size")))
                    .child(Input::new(size).aria_label(text("appearance.size"))),
            )
    }

    fn commit_font(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let field = match key {
            "gitwave-font-sans" => self.sans_font.clone(),
            "gitwave-font-sans-size" => self.sans_size.clone(),
            "gitwave-font-mono" => self.mono_font.clone(),
            "gitwave-font-mono-size" => self.mono_size.clone(),
            _ => return,
        };
        let raw = field.read(cx).value().to_string();
        let before = self
            .layout
            .read(cx)
            .prefs
            .appearance(key)
            .map(str::to_owned);
        self.layout
            .update(cx, |layout, _| layout.prefs.write_font(key, &raw));
        if key == "gitwave-font-mono" {
            let stored = self
                .layout
                .read(cx)
                .prefs
                .appearance(key)
                .map(str::to_owned);
            crate::fonts::use_stored_mono(stored.as_deref());
        }
        if key == "gitwave-font-mono-size" {
            let stored = self
                .layout
                .read(cx)
                .prefs
                .appearance(key)
                .map(str::to_owned);
            crate::fonts::use_stored_mono_size(stored.as_deref());
        }
        let after = self
            .layout
            .read(cx)
            .prefs
            .appearance(key)
            .map(str::to_owned);
        let shown = after.clone().unwrap_or_default();
        field.update(cx, |input, cx| input.set_value(shown, window, cx));
        if before != after {
            cx.refresh_windows();
        }
        cx.notify();
    }

    fn appearance_choice(
        &self,
        group: &'static str,
        index: usize,
        label: &'static str,
        selected: bool,
        cx: &Context<Self>,
    ) -> gpui_kit::base::Button {
        gpui_kit::base::Button::new((group, index))
            .accessibility_label(label)
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(crate::palette::border()))
            .text_size(px(12.))
            .text_color(rgb(if selected {
                crate::palette::accent()
            } else {
                crate::palette::text_primary()
            }))
            .when(selected, |button| {
                button.bg(rgb(crate::palette::selection()))
            })
            .child(label)
            .on_click(cx.listener(move |view, _, _, cx| match group {
                "theme" => view.set_theme(
                    match index {
                        0 => "light",
                        1 => "dark",
                        _ => "system",
                    },
                    cx,
                ),
                _ => view.set_palette(if index == 1 { "tide" } else { "native-blue" }, cx),
            }))
    }

    fn set_theme(&mut self, theme: &'static str, cx: &mut Context<Self>) {
        if theme_choice(self.layout.read(cx).prefs.appearance("gitwave-theme")) == theme {
            return;
        }
        self.layout
            .update(cx, |layout, _| layout.prefs.set_theme(theme));
        crate::palette::use_theme(Some(theme), cx);
        crate::palette::install(cx);
        cx.refresh_windows();
        cx.notify();
    }

    fn set_palette(&mut self, palette: &'static str, cx: &mut Context<Self>) {
        if palette_choice(self.layout.read(cx).prefs.appearance("gitwave-palette")) == palette {
            return;
        }
        self.layout
            .update(cx, |layout, _| layout.prefs.set_color_palette(palette));
        crate::palette::use_stored(Some(palette));
        crate::palette::install(cx);
        cx.refresh_windows();
        cx.notify();
    }

    fn language_section(&self, cx: &Context<Self>) -> Div {
        let ui_language = if crate::commit_header::chinese_ui() {
            "zh-CN"
        } else {
            "en"
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(section_heading(text("general.uiLanguage")))
            .child(Self::language_switch(
                "ui-language",
                text("general.uiLanguage"),
                &[("en", "English"), ("zh-CN", "中文")],
                ui_language,
                Self::set_ui_language,
                cx,
            ))
            .child(hint_text(text("general.uiLanguageHint")))
            .child(section_heading(text("general.aiLanguage")))
            .child(Self::language_switch(
                "ai-language",
                text("general.aiLanguage"),
                &[
                    ("en", "English"),
                    ("zh", "中文"),
                    ("ja", "日本語"),
                    ("ko", "한국어"),
                ],
                crate::preferences::ai_language(),
                Self::set_ai_language,
                cx,
            ))
            .child(hint_text(text("general.aiLanguageHint")))
    }

    fn language_switch(
        group: &'static str,
        title: &'static str,
        choices: &'static [(&'static str, &'static str)],
        current: &str,
        set_language: fn(&mut Self, &'static str, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> ToggleGroup {
        ToggleGroup::new(group)
            .aria_label(title)
            .flex()
            .items_center()
            .p(px(2.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(crate::palette::border_default()))
            .bg(rgb(crate::palette::elevated()))
            .children(
                choices
                    .iter()
                    .enumerate()
                    .map(|(index, &(language, label))| {
                        let selected = current == language;
                        let select = cx.listener(move |view, _, _, cx| {
                            set_language(view, language, cx);
                        });
                        Toggle::new((group, index))
                            .accessibility_label(label)
                            .pressed(selected)
                            .h(px(28.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(transparent_black())
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(rgb(crate::palette::text_secondary()))
                            .focus_visible(|segment| {
                                segment.border_color(rgb(crate::palette::text_secondary()))
                            })
                            .when(selected, |segment| {
                                segment
                                    .bg(rgb(crate::palette::elevated_selection()))
                                    .text_color(rgb(crate::palette::text_primary()))
                            })
                            .when(!selected, |segment| {
                                segment
                                    .hover(|segment| segment.bg(rgb(crate::palette::row_hover())))
                            })
                            .child(label)
                            .on_change(move |_, event, window, cx| select(event, window, cx))
                    }),
            )
    }

    fn set_ui_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        let stored = self.layout.read(cx).prefs.appearance("gitwave.language");
        if ui_language_is_saved(stored, language) {
            return;
        }
        let visible = (language == "zh-CN") != crate::commit_header::chinese_ui();
        self.layout.update(cx, |layout, _| {
            layout.prefs.set_ui_language(language);
        });
        crate::commit_header::use_stored_ui_language(Some(language));
        if visible {
            crate::workspace_edit::refresh_native_menus();
            cx.refresh_windows();
        }
        cx.notify();
    }

    fn set_ai_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        if crate::preferences::ai_language() == language {
            return;
        }
        self.layout.update(cx, |layout, _| {
            layout.prefs.set_ai_language(language);
        });
        crate::preferences::use_ai_language(Some(language));
        cx.notify();
    }

    fn chord_choice(
        &self,
        index: usize,
        chord: &'static str,
        cx: &Context<Self>,
    ) -> gpui_kit::base::Button {
        let selected = self.palette_chord == chord;
        let label = crate::command_palette::chord_label(chord, cfg!(target_os = "macos"));
        gpui_kit::base::Button::new(("palette-chord", index))
            .accessibility_label(label)
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(crate::palette::border()))
            .text_size(px(12.))
            .text_color(rgb(if selected {
                crate::palette::accent()
            } else {
                crate::palette::text_primary()
            }))
            .when(selected, |button| {
                button.bg(rgb(crate::palette::selection()))
            })
            .child(label)
            .on_click(cx.listener(move |view, _, _, cx| view.set_palette_chord(chord, cx)))
    }

    fn set_palette_chord(&mut self, chord: &'static str, cx: &mut Context<Self>) {
        if self.palette_chord == chord {
            return;
        }
        let previous = self.palette_chord;
        self.layout.update(cx, |layout, _| {
            layout.prefs.set_palette_shortcut(chord);
        });
        self.palette_chord = chord;
        crate::command_palette::apply_shortcut(previous, chord, cx);
        cx.notify();
    }

    fn policy_choice(
        &self,
        index: usize,
        label: &'static str,
        selected: bool,
        force: bool,
        busy: bool,
        cx: &Context<Self>,
    ) -> gpui_kit::base::Button {
        gpui_kit::base::Button::new(("repo-offline", index))
            .disabled(busy || self.repo_id.is_none())
            .accessibility_label(label)
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(crate::palette::border()))
            .text_size(px(12.))
            .text_color(rgb(if selected {
                crate::palette::accent()
            } else {
                crate::palette::text_primary()
            }))
            .when(selected, |button| {
                button.bg(rgb(crate::palette::selection()))
            })
            .child(label)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.set_repo_offline(force, window, cx);
            }))
    }

    fn show_repo_policy(&mut self, workspace: &gitwave_core::domain::workspace::Workspace) {
        let repo = workspace
            .last_active_repo_id
            .as_deref()
            .and_then(|id| workspace.repos.iter().find(|repo| repo.id == id));
        let Some(repo) = repo else {
            self.repo_id = None;
            self.repo_label.clear();
            self.repo_offline = false;
            return;
        };
        self.repo_id = Some(repo.id.clone());
        self.repo_label = repo
            .nickname
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| repo.path.clone());
        self.repo_offline = repo
            .settings_override
            .as_ref()
            .is_some_and(|settings| settings.ai_offline);
    }

    fn set_repo_offline(&mut self, offline: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.repo_write.is_some() || self.repo_offline == offline {
            return;
        }
        let Some(workspace_id) = self.workspace_id.clone() else {
            return;
        };
        let Some(repo_id) = self.repo_id.clone() else {
            return;
        };
        self.repo_error = None;
        let core = self.core.clone();
        self.repo_write = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { set_repo_ai_offline(&core, &workspace_id, &repo_id, offline) })
                .await;
            _ = view.update_in(cx, |view, window, cx| {
                view.repo_write = None;
                let succeeded = result.is_ok();
                match result {
                    Ok(()) => view.repo_offline = offline,
                    Err(error) => view.repo_error = Some(locale::app_error(&error)),
                }
                let still_busy = view.write.is_some()
                    || view.ai_write.is_some()
                    || view.repo_write.is_some()
                    || view.updates.read(cx).saving_preference();
                if take_close_when_idle(still_busy, succeeded, &mut view.close_on_success) {
                    view.closing = true;
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn updates_section(&self, cx: &Context<Self>) -> impl IntoElement {
        use update_check::{State, Status};

        let updates = self.updates.read(cx);
        let detail = match &updates.status {
            Status::Idle => None,
            Status::Checking => Some(text("general.checking").to_owned()),
            Status::Current => Some(text("general.upToDate").to_owned()),
            Status::Available(release) => Some(
                text("general.available").replace("{{version}}", &format!("v{}", release.version)),
            ),
            Status::Failed(error) => Some(format!("{} · {error}", text("general.checkFailed"))),
        };
        let version = crate::about::version_label();
        let status = detail.map_or_else(
            || version.to_owned(),
            |detail| format!("{version} · {detail}"),
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_heading(text("general.updates")))
            .child(ui::checkbox(
                cx,
                "auto-update-toggle",
                text("general.autoUpdateCheckbox"),
                updates.auto_update,
                cx.listener(|view, enabled: &bool, _, cx| {
                    view.updates
                        .update(cx, |updates, cx| updates.set_auto_update(*enabled, cx));
                }),
            ))
            .child(hint_text(text("general.updatesHint")))
            .when(updates.saving_preference(), |section| {
                section.child(
                    div()
                        .id("auto-update-saving")
                        .role(Role::Status)
                        .child(hint_text(locale::label("Saving…", "保存中…"))),
                )
            })
            .when_some(updates.preference_error.as_ref(), |section, error| {
                section.child(
                    div()
                        .id("auto-update-error")
                        .role(Role::Alert)
                        .text_color(rgb(0xc23d43))
                        .child(locale::app_error(error)),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("check-for-updates")
                            .small()
                            .outline()
                            .disabled(matches!(updates.status, Status::Checking))
                            .label(text("general.checkForUpdates"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.updates.update(cx, State::check);
                            })),
                    )
                    .when(matches!(updates.status, Status::Available(_)), |row| {
                        row.child(
                            Button::new("view-update")
                                .small()
                                .outline()
                                .disabled(self.write.is_some() || updates.saving_preference())
                                .label(text("general.viewUpdate"))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    update_check::present_available(&view.updates, window, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .id("update-check-status")
                            .role(Role::Status)
                            .min_w_0()
                            .child(hint_text(status)),
                    ),
            )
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
                let still_busy = view.write.is_some()
                    || view.ai_write.is_some()
                    || view.repo_write.is_some()
                    || view.updates.read(cx).saving_preference();
                if take_close_when_idle(still_busy, succeeded, &mut view.close_on_success) {
                    view.closing = true;
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show_provider(
        &mut self,
        settings: gitwave_core::domain::workspace::WorkspaceSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai_choice = crate::ai_settings::provider_choice(settings.ai_provider.as_deref());
        self.ai_offline = settings.ai_offline;
        let model = settings.ai_model.unwrap_or_default();
        self.ai_model
            .update(cx, |input, cx| input.set_value(model, window, cx));
        let base = settings.ai_base_url.unwrap_or_default();
        self.ai_base
            .update(cx, |input, cx| input.set_value(base, window, cx));
        let templates = [
            settings.prompt_templates.commit,
            settings.prompt_templates.conflict,
            settings.prompt_templates.pr,
            settings.prompt_templates.reflog,
            settings.prompt_templates.health,
        ];
        for (input, value) in self.ai_templates.iter().zip(templates) {
            let text = value.unwrap_or_default();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.failover.clear();
        for entry in settings.ai_failover {
            let Some(provider) = crate::ai_settings::provider_choice(Some(&entry.provider)) else {
                continue;
            };
            let model = entry.model.unwrap_or_default();
            let base_url = entry.base_url;
            let model = self.failover_model(model, window, cx);
            self.failover.push(FailoverDraft {
                provider,
                model,
                base_url,
            });
        }
        self.refresh_key_status(window, cx);
    }

    fn refresh_key_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_key_epoch = self.ai_key_epoch.wrapping_add(1);
        let epoch = self.ai_key_epoch;
        self.ai_has_key = false;
        self.ai_key.update(cx, |input, cx| {
            input.set_placeholder(locale::ai("apiKey"), window, cx);
        });
        let Some(provider) = crate::ai_settings::key_provider(self.ai_choice) else {
            return;
        };
        let Some(id) = self.workspace_id.clone() else {
            return;
        };
        let provider = provider.to_owned();
        let queried = provider.clone();
        cx.spawn_in(window, async move |view, cx| {
            let status = cx
                .background_executor()
                .spawn(async move { get_ai_key_status(id, provider) })
                .await;
            _ = view.update_in(cx, |view, window, cx| {
                if !key_status_current(view.ai_key_epoch, epoch, view.ai_choice, &queried) {
                    return;
                }
                let has_key = status.as_ref().ok().is_some_and(|status| status.has_key);
                view.ai_has_key = has_key;
                let placeholder = if has_key {
                    locale::ai("apiKeyKeep")
                } else {
                    locale::ai("apiKey")
                };
                view.ai_key.update(cx, |input, cx| {
                    input.set_placeholder(placeholder, window, cx)
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn detect_ollama(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ai_editable() || self.ai_choice != Some("ollama") {
            return;
        }
        let base = crate::ai_settings::template_value(&self.ai_base.read(cx).value());
        self.ai_error = None;
        self.ai_notice = None;
        self.ai_models.clear();
        self.ai_saved = false;
        self.ai_write = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match crate::native_runtime::runtime() {
                        Ok(runtime) => runtime.block_on(probe_ollama(base)),
                        Err(error) => Err(AppError::unknown("ai.runtime", error.to_string())),
                    }
                })
                .await;
            _ = view.update_in(cx, |view, window, cx| {
                view.ai_write = None;
                let succeeded = result.is_ok();
                match result {
                    Ok(models) => {
                        let count = models.len();
                        view.ai_models = models;
                        view.ai_notice = Some(if count == 0 {
                            locale::ai("ollamaNoModels").to_owned()
                        } else {
                            locale::ai("ollamaFound").replace("{{num}}", &count.to_string())
                        });
                    }
                    Err(error) => view.ai_error = Some(locale::app_error(&error)),
                }
                let still_busy = view.write.is_some()
                    || view.ai_write.is_some()
                    || view.repo_write.is_some()
                    || view.updates.read(cx).saving_preference();
                if take_close_when_idle(still_busy, succeeded, &mut view.close_on_success) {
                    view.closing = true;
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn clear_stored_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ai_editable() {
            return;
        }
        let Some(provider) = crate::ai_settings::key_provider(self.ai_choice) else {
            return;
        };
        let Some(id) = self.workspace_id.clone() else {
            return;
        };
        self.ai_error = None;
        self.ai_notice = None;
        self.ai_saved = false;
        self.ai_key_epoch = self.ai_key_epoch.wrapping_add(1);
        let epoch = self.ai_key_epoch;
        let provider = provider.to_owned();
        let queried = provider.clone();
        self.ai_write = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { clear_ai_api_key(id, provider) })
                .await;
            _ = view.update_in(cx, |view, window, cx| {
                view.ai_write = None;
                let succeeded = result.is_ok();
                if key_status_current(view.ai_key_epoch, epoch, view.ai_choice, &queried) {
                    match &result {
                        Ok(()) => {
                            view.ai_has_key = false;
                            view.ai_notice = Some(locale::ai("apiKeyCleared").to_owned());
                            view.ai_key.update(cx, |input, cx| {
                                input.set_value(String::new(), window, cx);
                                input.set_placeholder(locale::ai("apiKey"), window, cx);
                            });
                        }
                        Err(error) => view.ai_error = Some(locale::app_error(error)),
                    }
                }
                let still_busy = view.write.is_some()
                    || view.ai_write.is_some()
                    || view.repo_write.is_some()
                    || view.updates.read(cx).saving_preference();
                if take_close_when_idle(still_busy, succeeded, &mut view.close_on_success) {
                    view.closing = true;
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn failover_model(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let model = cx.new(|cx| {
            InputState::new(window, cx).placeholder(locale::ai("fallback.modelPlaceholder"))
        });
        model.update(cx, |input, cx| input.set_value(value, window, cx));
        cx.subscribe_in(&model, window, |view: &mut Settings, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                view.mark_ai_dirty(cx);
            }
        })
        .detach();
        model
    }

    fn ai_editable(&self) -> bool {
        self.ai_write.is_none()
            && self.write.is_none()
            && self.ai_loaded
            && self.workspace_id.is_some()
    }

    fn add_failover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ai_editable() {
            return;
        }
        let model = self.failover_model(String::new(), window, cx);
        self.failover.push(FailoverDraft {
            provider: "ollama",
            model,
            base_url: None,
        });
        self.mark_ai_dirty(cx);
    }

    fn remove_failover(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.ai_editable() || index >= self.failover.len() {
            return;
        }
        self.failover.remove(index);
        self.mark_ai_dirty(cx);
    }

    fn move_failover(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        if !self.ai_editable() {
            return;
        }
        let Some(next) = index.checked_add_signed(delta) else {
            return;
        };
        if next >= self.failover.len() {
            return;
        }
        self.failover.swap(index, next);
        self.mark_ai_dirty(cx);
    }

    fn save_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_write.is_some() || !self.ai_loaded {
            return;
        }
        let Some(id) = self.workspace_id.clone() else {
            return;
        };
        self.ai_error = None;
        self.ai_saved = false;
        let choice = self.ai_choice;
        let offline = self.ai_offline;
        let model = self.ai_model.read(cx).value().to_string();
        let base = self.ai_base.read(cx).value().to_string();
        let key = self.ai_key.read(cx).value().to_string();
        let templates = self
            .ai_templates
            .clone()
            .map(|input| input.read(cx).value().to_string());
        let failover = self
            .failover
            .iter()
            .map(|row| {
                (
                    row.provider.to_owned(),
                    row.model.read(cx).value().to_string(),
                    row.base_url.clone(),
                )
            })
            .collect::<Vec<_>>();
        let core = self.core.clone();
        self.ai_write = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut found = get_workspace(&core, id.clone())?;
                    crate::ai_settings::apply_provider(
                        &mut found.settings,
                        choice,
                        &model,
                        offline,
                    );
                    crate::ai_settings::apply_base_url(&mut found.settings, &base);
                    let templates = [
                        templates[0].as_str(),
                        templates[1].as_str(),
                        templates[2].as_str(),
                        templates[3].as_str(),
                        templates[4].as_str(),
                    ];
                    crate::ai_settings::apply_templates(&mut found.settings, templates);
                    let failover = failover
                        .iter()
                        .map(|(provider, model, base_url)| {
                            (provider.as_str(), model.as_str(), base_url.as_deref())
                        })
                        .collect::<Vec<_>>();
                    crate::ai_settings::apply_failover(&mut found.settings, &failover);
                    update_workspace_settings(&core, id.clone(), found.settings)?;
                    if let Some((provider, secret)) = crate::ai_settings::key_to_store(choice, &key)
                    {
                        set_ai_api_key(id.clone(), provider.to_owned(), secret)?;
                    }
                    get_workspace(&core, id)
                })
                .await;
            _ = view.update_in(cx, |view, window, cx| {
                view.ai_write = None;
                let succeeded = result.is_ok();
                match result {
                    Ok(found) => {
                        view.show_provider(found.settings, window, cx);
                        view.ai_key.update(cx, |input, cx| {
                            input.set_value(String::new(), window, cx);
                        });
                        view.ai_notice = None;
                        view.ai_saved = true;
                    }
                    Err(error) => view.ai_error = Some(locale::app_error(&error)),
                }
                let still_busy = view.write.is_some()
                    || view.ai_write.is_some()
                    || view.repo_write.is_some()
                    || view.updates.read(cx).saving_preference();
                if take_close_when_idle(still_busy, succeeded, &mut view.close_on_success) {
                    view.closing = true;
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn failover_row(&self, index: usize, busy: bool, cx: &Context<Self>) -> Div {
        let row = &self.failover[index];
        let locked = busy || self.workspace_id.is_none();
        let choices = [
            ("openai", locale::ai("provider.openai")),
            ("anthropic", locale::ai("provider.anthropic")),
            ("ollama", locale::ai("provider.ollama")),
        ];
        let label = locale::ai("fallback.ariaLabel")
            .replace("{{num}}", &index.saturating_add(1).to_string());
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .children(choices.into_iter().enumerate().map(
                        |(choice_index, (choice, name))| {
                            let selected = row.provider == choice;
                            gpui_kit::base::Button::new((
                                "failover-choice",
                                index * 3 + choice_index,
                            ))
                            .disabled(locked)
                            .accessibility_label(format!("{label} {name}"))
                            .h(px(28.))
                            .px(px(6.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(crate::palette::border()))
                            .text_size(px(12.))
                            .when(selected, |button| {
                                button
                                    .bg(rgb(crate::palette::selection()))
                                    .text_color(rgb(crate::palette::accent()))
                            })
                            .child(name)
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if !view.ai_editable() {
                                        return;
                                    }
                                    if let Some(row) = view.failover.get_mut(index) {
                                        row.provider = choice;
                                        view.mark_ai_dirty(cx);
                                    }
                                },
                            ))
                        },
                    )),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&row.model)
                        .aria_label(label.clone())
                        .disabled(locked),
                ),
            )
            .child(
                gpui_kit::base::Button::new(("failover-up", index))
                    .disabled(locked || index == 0)
                    .accessibility_label(locale::ai("fallback.moveUp"))
                    .h(px(28.))
                    .px(px(6.))
                    .text_size(px(12.))
                    .child(locale::ai("fallback.moveUp"))
                    .on_click(cx.listener(move |view, _, _, cx| view.move_failover(index, -1, cx))),
            )
            .child(
                gpui_kit::base::Button::new(("failover-down", index))
                    .disabled(locked || index + 1 == self.failover.len())
                    .accessibility_label(locale::ai("fallback.moveDown"))
                    .h(px(28.))
                    .px(px(6.))
                    .text_size(px(12.))
                    .child(locale::ai("fallback.moveDown"))
                    .on_click(cx.listener(move |view, _, _, cx| view.move_failover(index, 1, cx))),
            )
            .child(
                gpui_kit::base::Button::new(("failover-remove", index))
                    .disabled(locked)
                    .accessibility_label(locale::ai("fallback.remove"))
                    .h(px(28.))
                    .px(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(0xff383c))
                    .child(locale::ai("fallback.remove"))
                    .on_click(cx.listener(move |view, _, _, cx| view.remove_failover(index, cx))),
            )
    }

    fn mark_ai_dirty(&mut self, cx: &mut Context<Self>) {
        if self.ai_saved || self.ai_notice.is_some() {
            self.ai_saved = false;
            self.ai_notice = None;
            cx.notify();
        }
    }

    fn template_row(
        &self,
        index: usize,
        label: &'static str,
        busy: bool,
        _cx: &Context<Self>,
    ) -> Div {
        let label = locale::ai(label);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(hint_text(label))
            .child(
                Input::new(&self.ai_templates[index])
                    .aria_label(label)
                    .disabled(busy || self.workspace_id.is_none()),
            )
    }

    fn ai_section(&self, cx: &Context<Self>) -> impl IntoElement {
        let title = if self.workspace_name.is_empty() {
            locale::ai("title").to_owned()
        } else {
            locale::ai("titleWithWorkspace").replace("{{name}}", &self.workspace_name)
        };
        let busy = self.ai_write.is_some() || self.write.is_some() || !self.ai_loaded;
        let choices = [
            (None, locale::label("Not configured", "未配置")),
            (Some("openai"), locale::ai("provider.openai")),
            (Some("anthropic"), locale::ai("provider.anthropic")),
            (Some("ollama"), locale::ai("provider.ollama")),
        ];
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(locale::ai("description")),
            )
            .when_some(
                self.ai_rules.as_deref().and_then(repo_rules_notice),
                |section, notice| section.child(hint_text(notice)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(
                        choices
                            .into_iter()
                            .enumerate()
                            .map(|(index, (choice, label))| {
                                let selected = self.ai_choice == choice;
                                gpui_kit::base::Button::new(("ai-choice", index))
                                    .disabled(busy || self.workspace_id.is_none())
                                    .accessibility_label(label)
                                    .h(px(28.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(rgb(crate::palette::border()))
                                    .text_size(px(12.))
                                    .when(selected, |button| {
                                        button
                                            .bg(rgb(crate::palette::selection()))
                                            .text_color(rgb(crate::palette::accent()))
                                    })
                                    .child(label)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        if !view.ai_editable() {
                                            return;
                                        }
                                        view.ai_choice = choice;
                                        view.ai_models.clear();
                                        view.ai_saved = false;
                                        view.ai_notice = None;
                                        view.refresh_key_status(window, cx);
                                        cx.notify();
                                    }))
                            }),
                    ),
            )
            .child(
                Input::new(&self.ai_model)
                    .aria_label(locale::ai("modelPlaceholder"))
                    .disabled(busy || self.workspace_id.is_none()),
            )
            .child(
                Input::new(&self.ai_base)
                    .aria_label(locale::ai("baseUrlPlaceholder"))
                    .disabled(busy || self.workspace_id.is_none()),
            )
            .child(hint_text(match self.ai_choice {
                Some("anthropic") => locale::ai("baseUrlHint.anthropic"),
                Some("ollama") => locale::ai("baseUrlHint.ollama"),
                _ => locale::ai("baseUrlHint.openai"),
            }))
            .when(self.ai_choice == Some("ollama"), |section| {
                let found = self.ai_models.join(", ");
                section
                    .child(
                        gpui_kit::base::Button::new("ai-detect-ollama")
                            .disabled(busy || self.workspace_id.is_none())
                            .accessibility_label(locale::ai("detectOllama"))
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .child(locale::ai("detectOllama"))
                            .on_click(
                                cx.listener(|view, _, window, cx| view.detect_ollama(window, cx)),
                            ),
                    )
                    .when(!found.is_empty(), |section| section.child(hint_text(found)))
            })
            .when(
                crate::ai_settings::key_provider(self.ai_choice).is_some(),
                |section| {
                    let label = if self.ai_has_key {
                        locale::ai("apiKeyKeep")
                    } else {
                        locale::ai("apiKey")
                    };
                    section
                        .child(
                            Input::new(&self.ai_key)
                                .aria_label(label)
                                .disabled(busy || self.workspace_id.is_none()),
                        )
                        .when(self.ai_has_key, |section| {
                            section.child(
                                gpui_kit::base::Button::new("ai-clear-key")
                                    .disabled(busy || self.workspace_id.is_none())
                                    .accessibility_label(locale::ai("clearStoredKey"))
                                    .h(px(28.))
                                    .px(px(8.))
                                    .text_size(px(12.))
                                    .text_color(rgb(0xff383c))
                                    .child(locale::ai("clearStoredKey"))
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.clear_stored_key(window, cx)
                                    })),
                            )
                        })
                },
            )
            .child(section_heading(locale::ai("templates.show")))
            .child(self.template_row(0, "templates.commitLabel", busy, cx))
            .child(self.template_row(1, "templates.conflictLabel", busy, cx))
            .child(self.template_row(2, "templates.prLabel", busy, cx))
            .child(self.template_row(3, "templates.reflogLabel", busy, cx))
            .child(self.template_row(4, "templates.healthLabel", busy, cx))
            .child(
                ui::checkbox(
                    cx,
                    "ai-offline",
                    locale::ai("offlineMode"),
                    self.ai_offline,
                    cx.listener(|view, checked: &bool, _, cx| {
                        if view.ai_write.is_some()
                            || view.write.is_some()
                            || !view.ai_loaded
                            || view.workspace_id.is_none()
                        {
                            return;
                        }
                        view.ai_offline = *checked;
                        view.mark_ai_dirty(cx);
                    }),
                )
                .disabled(busy || self.workspace_id.is_none()),
            )
            .child(section_heading(locale::ai("fallback.label")))
            .child(hint_text(locale::ai("fallback.hint")))
            .children({
                let count = self.failover.len();
                (0..count).map(|index| self.failover_row(index, busy, cx))
            })
            .child(
                gpui_kit::base::Button::new("failover-add")
                    .disabled(busy || self.workspace_id.is_none())
                    .accessibility_label(locale::ai("fallback.add"))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .child(locale::ai("fallback.add"))
                    .on_click(cx.listener(|view, _, window, cx| view.add_failover(window, cx))),
            )
            .child(ui::primary(
                cx,
                ui::button(
                    cx,
                    locale::ai("actions.save"),
                    self.workspace_id.is_some() && !busy,
                    cx.listener(|view, _, window, cx| view.save_provider(window, cx)),
                ),
            ))
            .when(!self.ai_loaded && self.ai_error.is_none(), |section| {
                section.child(hint_text(locale::label("Loading…", "正在加载…")))
            })
            .when(self.ai_saved, |section| {
                section.child(hint_text(locale::ai("saved")))
            })
            .when_some(self.ai_notice.clone(), |section, notice| {
                section.child(hint_text(notice))
            })
            .when_some(self.ai_error.clone(), |section, error| {
                section.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0xff383c))
                        .child(error),
                )
            })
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
                                .border_color(rgb(if selected {
                                    crate::palette::accent()
                                } else {
                                    crate::palette::border_default()
                                }))
                                .when(!selected, |button| {
                                    button.hover(|button| {
                                        button.border_color(rgb(crate::palette::border_strong()))
                                    })
                                })
                                .bg(rgb(if selected {
                                    crate::palette::accent_wash(5)
                                } else {
                                    crate::palette::elevated()
                                }))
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
            (Section::General, text("sections.general"), "settings-2"),
            (Section::Appearance, text("sections.appearance"), "monitor"),
            (Section::Ai, locale::ai("title"), "sparkles"),
            (Section::Network, text("sections.network"), "globe"),
            (Section::Ssh, text("sections.ssh"), "key"),
        ];
        div()
            .track_focus(&self.focus)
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
                    .border_color(rgb(crate::palette::border()))
                    .children(sections.into_iter().enumerate().map(
                        |(index, (section, label, glyph))| {
                            gpui_kit::base::Button::new(("settings-section", index))
                                .disabled(self.write.is_some() || self.ai_write.is_some())
                                .accessibility_label(label)
                                .w_full()
                                .h(px(40.))
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded(px(6.))
                                .when(self.section == section, |button| {
                                    button
                                        .bg(rgb(crate::palette::selection()))
                                        .text_color(rgb(crate::palette::accent()))
                                })
                                .when(self.section != section, |button| {
                                    button.hover(|button| {
                                        button.bg(rgb(crate::palette::accent_wash(5)))
                                    })
                                })
                                .child(icon(glyph, 15.))
                                .child(label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if view.section == Section::Ssh && section != Section::Ssh {
                                        view.ssh.update(cx, |panel, cx| {
                                            panel.dismiss_inline(window, cx);
                                        });
                                    }
                                    let entering =
                                        section == Section::Ssh && view.section != section;
                                    view.section = section;
                                    if entering {
                                        view.ssh.update(cx, |panel, cx| panel.refresh(cx));
                                    }
                                    view.present_pending_update(window, cx);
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
                        Section::Appearance => self.appearance(cx).into_any_element(),
                        Section::Network => self.network(cx).into_any_element(),
                        Section::Ssh => self.ssh.clone().into_any_element(),
                        Section::Ai => self.ai_section(cx).into_any_element(),
                    }),
            )
    }
}

fn ui_language_is_saved(stored: Option<&str>, language: &str) -> bool {
    stored == Some(language)
}

fn theme_choice(stored: Option<&str>) -> &'static str {
    match stored {
        Some("dark") => "dark",
        Some("light") => "light",
        _ => "system",
    }
}

fn palette_choice(stored: Option<&str>) -> &'static str {
    if stored == Some("tide") {
        "tide"
    } else {
        "native-blue"
    }
}

fn repo_policy_key(workspace_offline: bool, repo_forced: bool) -> &'static str {
    if workspace_offline || repo_forced {
        "scoped.local"
    } else {
        "scoped.online"
    }
}

fn section_heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(crate::palette::text_muted()))
        .child(text.into())
}

fn hint_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(crate::palette::text_muted()))
        .child(text.into())
}

fn take_close_when_idle(busy: bool, succeeded: bool, close_requested: &mut bool) -> bool {
    if busy || !succeeded {
        false
    } else {
        std::mem::take(close_requested)
    }
}

fn key_status_current(epoch: u64, expected: u64, choice: Option<&str>, queried: &str) -> bool {
    epoch == expected && crate::ai_settings::key_provider(choice) == Some(queried)
}

fn repo_rules_notice(rules: &str) -> Option<String> {
    let trimmed = rules.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars = trimmed.chars().count();
    Some(format!(
        "{}{}{}",
        locale::ai("repoRules.prefix"),
        ".gitwave/AI.md",
        locale::ai("repoRules.suffix").replace("{{chars}}", &chars.to_string()),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        key_status_current, palette_choice, repo_policy_key, repo_rules_notice,
        take_close_when_idle, theme_choice, ui_language_is_saved,
    };

    #[test]
    fn a_busy_or_failed_write_keeps_the_close_request() {
        let mut close = true;
        assert!(!take_close_when_idle(true, true, &mut close));
        assert!(close);
        assert!(!take_close_when_idle(false, false, &mut close));
        assert!(close);
        assert!(take_close_when_idle(false, true, &mut close));
        assert!(!close);
    }

    #[test]
    fn a_stale_key_lookup_does_not_apply() {
        assert!(key_status_current(2, 2, Some("openai"), "openai"));
        assert!(!key_status_current(3, 2, Some("openai"), "openai"));
        assert!(!key_status_current(2, 2, Some("anthropic"), "openai"));
        assert!(!key_status_current(2, 2, Some("ollama"), "openai"));
        assert!(!key_status_current(2, 2, None, "anthropic"));
    }

    #[test]
    fn a_blank_rules_file_has_no_notice_and_text_is_counted() {
        assert!(repo_rules_notice(" \n ").is_none());
        let notice = repo_rules_notice("  hello  ").expect("notice");
        assert!(notice.contains(".gitwave/AI.md"));
        assert!(notice.contains('5'));
        assert!(!notice.contains("hello"));
    }

    #[test]
    fn an_unset_ui_language_still_needs_to_be_saved() {
        assert!(!ui_language_is_saved(None, "en"));
        assert!(!ui_language_is_saved(None, "zh-CN"));
        assert!(ui_language_is_saved(Some("en"), "en"));
        assert!(!ui_language_is_saved(Some("zh-CN"), "en"));
    }

    #[test]
    fn an_unset_theme_follows_the_system_and_native_blue() {
        assert_eq!(theme_choice(None), "system");
        assert_eq!(theme_choice(Some("dark")), "dark");
        assert_eq!(theme_choice(Some("light")), "light");
        assert_eq!(theme_choice(Some("nope")), "system");
        assert_eq!(palette_choice(None), "native-blue");
        assert_eq!(palette_choice(Some("tide")), "tide");
        assert_eq!(palette_choice(Some("native-blue")), "native-blue");
    }

    #[test]
    fn an_unknown_ai_language_stays_english() {
        assert_eq!(crate::preferences::reply_language(Some("ja")), "ja");
        assert_eq!(crate::preferences::reply_language(Some("zh-CN")), "en");
        assert_eq!(crate::preferences::reply_language(None), "en");
    }

    #[test]
    fn an_unknown_palette_chord_stays_on_the_default() {
        use crate::preferences::stored_palette_chord;
        assert_eq!(stored_palette_chord(None), "Mod+K");
        assert_eq!(stored_palette_chord(Some("Mod+Alt+K")), "Mod+Alt+K");
        assert_eq!(stored_palette_chord(Some("Delete")), "Mod+K");
        assert_eq!(
            stored_palette_chord(Some(r#"{"state":{"chord":"Mod+Shift+K"},"version":0}"#)),
            "Mod+Shift+K"
        );
    }

    #[test]
    fn a_repo_force_makes_the_effective_policy_offline() {
        assert_eq!(repo_policy_key(false, false), "scoped.online");
        assert_eq!(repo_policy_key(false, true), "scoped.local");
        assert_eq!(repo_policy_key(true, false), "scoped.local");
        assert_eq!(repo_policy_key(true, true), "scoped.local");
    }
}
