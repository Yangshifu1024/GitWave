use gitwave_core::{
    application::{
        AppContext, auto_refresh,
        desktop_preferences::{
            APPEARANCE_KEY, AUTO_UPDATE_KEY, DEFAULT_SHORTCUTS, LANGUAGE_KEY, REPLY_LANGUAGE_KEY,
            SHORTCUTS_KEY, SHOW_RESOURCE_USAGE_KEY,
        },
        desktop_services::{interface_settings, sanitize_ai_language},
        get_proxy_settings, set_proxy_settings,
        use_cases::{get_workspace, set_repo_ai_offline},
    },
    domain::{
        app_settings::{ProxyMode, ProxySettings},
        error::AppError,
        workspace::RepoRef,
    },
};
use nsh_base::{SelectItem, SelectValue, button};
use nsh_core::{
    element::{batch, input, set_color_scheme},
    keymap::Keystroke,
    platform::Appearance,
    prelude::*,
    t,
};
use nsh_icon_phosphor::Icon;

use crate::{
    appearance::{DEFAULT_MONO_FAMILY, Preference, Preferences, STYLE_KEY, Style, uses_radix},
    chrome::{self, glyph},
    locale,
    ui::segments,
    updater_feedback::Updates,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Shortcuts,
    Ai,
    Network,
    Ssh,
}

impl Section {
    fn pages() -> [(Self, &'static str, Icon); 6] {
        [
            (Self::General, "settings.sections.general", glyph::SETTINGS),
            (
                Self::Appearance,
                "settings.sections.appearance",
                glyph::MONITOR,
            ),
            (Self::Shortcuts, "settings.shortcuts.title", glyph::KEYBOARD),
            (Self::Ai, "ai.title", glyph::SPARKLES),
            (Self::Network, "settings.sections.network", glyph::GLOBE),
            (Self::Ssh, "settings.sections.ssh", glyph::KEY),
        ]
    }
}

pub(crate) fn heading(title: impl Fn() -> String + 'static) -> impl IntoElement {
    text(title).app_class("pt-1 text-[12px] text-muted-foreground")
}

fn hint(title: impl Fn() -> String + 'static) -> impl IntoElement {
    text(title).app_class("text-[12px] text-muted-foreground")
}

fn surface_field(readonly: impl Fn() -> bool + Copy + 'static) -> nsh_core::element::Input {
    let uses_radix = uses_radix();
    input()
        .app_class(move || {
            let class = if !uses_radix() {
                "h-8 rounded-md border border-input bg-sidebar px-2 focus:border-ring"
            } else if readonly() {
                "h-8 rounded-md border border-border bg-muted px-2 text-muted-foreground \
                 focus:outline-2 focus:outline-ring focus:outline-offset-[-1px]"
            } else {
                "h-8 rounded-md border border-input bg-background px-2 hover:border-ring \
                 focus:outline-2 focus:outline-ring focus:outline-offset-[-1px]"
            };
            Some(SharedString::from(class))
        })
        .readonly(readonly)
}

const REPLY_LANGUAGES: [(&str, &str); 4] = [
    ("en", "English"),
    ("zh", "中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
];

fn appearance(value: &str) -> Appearance {
    match value {
        "light" => Appearance::Light,
        "dark" => Appearance::Dark,
        _ => Appearance::System,
    }
}

pub(crate) const REFRESH_SHORTCUT: &str = "mod+r";
pub(crate) const LEGACY_SETTINGS_SHORTCUT: &str = "mod+,";
const SHORTCUT_LABEL_KEYS: [&str; 4] = [
    "settings.shortcuts.history",
    "settings.shortcuts.changes",
    "settings.shortcuts.settings",
    "settings.shortcuts.palette",
];

fn proxy_mode_key(mode: ProxyMode) -> &'static str {
    match mode {
        ProxyMode::System => "settings.network.modeSystem",
        ProxyMode::Manual => "settings.network.modeManual",
        ProxyMode::Off => "settings.network.modeOff",
    }
}

pub(crate) fn is_legacy_settings_shortcut(value: &str) -> bool {
    Keystroke::parse(value, os()).is_ok_and(|key| {
        key == Keystroke::parse(LEGACY_SETTINGS_SHORTCUT, os()).expect("legacy settings shortcut")
    })
}

fn validate_shortcuts(values: &[String; 4]) -> Result<(), (&'static str, &'static str)> {
    let mut used = std::collections::HashSet::new();
    // Refresh uses the workbench's fixed binding.
    used.insert(Keystroke::parse(REFRESH_SHORTCUT, os()).expect("refresh shortcut"));
    for (label, value) in SHORTCUT_LABEL_KEYS.into_iter().zip(values) {
        let key =
            Keystroke::parse(value, os()).map_err(|_| ("settings.shortcuts.invalid", label))?;
        if key.reserved(os()).is_some() {
            return Err(("settings.shortcuts.reserved", label));
        }
        let modifiers = key.modifiers;
        if !(modifiers.ctrl || modifiers.cmd || modifiers.alt) {
            return Err(("settings.shortcuts.modifierRequired", label));
        }
        if !used.insert(key) {
            return Err(("settings.shortcuts.conflict", label));
        }
    }
    Ok(())
}

fn stored_shortcuts(json: &str) -> Option<[String; 4]> {
    if let Ok(values) = serde_json::from_str::<[String; 4]>(json) {
        return validate_shortcuts(&values).is_ok().then_some(values);
    }
    let [history, changes, settings] = serde_json::from_str::<[String; 3]>(json).ok()?;
    ["mod+k", "mod+shift+k", "mod+alt+k", "mod+alt+shift+k"]
        .into_iter()
        .find_map(|palette| {
            let values = [
                history.clone(),
                changes.clone(),
                settings.clone(),
                palette.to_owned(),
            ];
            validate_shortcuts(&values).is_ok().then_some(values)
        })
}

#[derive(Clone, Copy)]
pub(crate) struct Settings {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    repo_policy: Signal<Option<RepoPolicy>>,
    policy_request: Signal<u64>,
    notice: Signal<SharedString>,
    open: Signal<bool>,
    busy: Signal<bool>,
    draft: Signal<Option<ProxySettings>>,
    error: Signal<Option<SharedString>>,
    appearance: Signal<Option<SharedString>>,
    language: Signal<Option<SharedString>>,
    reply_language: Signal<Option<SharedString>>,
    auto_update: Signal<Option<bool>>,
    show_resource_usage: Signal<Option<bool>>,
    updates: Updates,
    pub(crate) refresh: Signal<Option<auto_refresh::Preference>>,
    refresh_enabled: Signal<bool>,
    refresh_minutes: Signal<String>,
    pub(crate) shortcuts: Signal<[String; 4]>,
    shortcut_draft: Signal<[String; 4]>,
    ssh: crate::ssh_settings::SshSettings,
    section: Signal<Section>,
    preferences: Preferences,
    font_drafts: Signal<[String; Preference::ALL.len()]>,
    ai: crate::ai_settings::AiSettings,
}

#[derive(Clone, PartialEq, Eq)]
struct RepoPolicy {
    label: String,
    workspace_offline: bool,
    repo_offline: bool,
}

impl RepoPolicy {
    fn load(context: &AppContext, target: &RepoRef) -> Result<Self, AppError> {
        let workspace = get_workspace(context, target.workspace_id.clone())?;
        let repo = workspace
            .repos
            .iter()
            .find(|repo| repo.id == target.id && repo.path == target.path)
            .ok_or_else(|| {
                AppError::protocol("usecases.repo_not_found", "The selected repository changed")
            })?;
        Ok(Self {
            label: repo
                .nickname
                .as_ref()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(&repo.path)
                .clone(),
            workspace_offline: workspace.settings.ai_offline,
            repo_offline: repo
                .settings_override
                .as_ref()
                .is_some_and(|settings| settings.ai_offline),
        })
    }
}

impl Settings {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
        notice: Signal<SharedString>,
        workspace: Signal<Option<SharedString>>,
        preferences: Preferences,
        updates: Updates,
    ) -> Self {
        let settings = Self {
            owner: Owner::current(),
            context,
            repository,
            repo_policy: signal(None),
            policy_request: signal(0),
            notice,
            open: signal(false),
            busy: signal(false),
            draft: signal(None),
            error: signal(None),
            appearance: signal(None),
            language: signal(None),
            reply_language: signal(None),
            auto_update: signal(None),
            show_resource_usage: signal(None),
            updates,
            refresh: signal(None),
            refresh_enabled: signal(false),
            refresh_minutes: signal(String::new()),
            shortcuts: signal(DEFAULT_SHORTCUTS.map(str::to_owned)),
            shortcut_draft: signal(DEFAULT_SHORTCUTS.map(str::to_owned)),
            ssh: crate::ssh_settings::SshSettings::new(),
            section: signal(Section::General),
            preferences,
            font_drafts: signal(Default::default()),
            ai: crate::ai_settings::AiSettings::new(context, workspace, notice),
        };
        effect(move || {
            let open = settings.open.get() && settings.section.get() == Section::General;
            let target = repository.get();
            let request = settings.policy_request.get_untracked().wrapping_add(1);
            settings.policy_request.set(request);
            settings.repo_policy.set(None);
            if open && let Some((context, target)) = context.get().zip(target) {
                crate::ui::spawn_for(settings.owner, async move {
                    let result = blocking(move || RepoPolicy::load(&context, &target)).await;
                    if settings.policy_request.get_untracked() == request {
                        settings.show_policy_result(result);
                    }
                });
            }
        });
        effect(move || {
            let Some(context) = context.get() else { return };
            crate::ui::spawn_for(settings.owner, async move {
                let result = blocking(move || {
                    let refresh = auto_refresh::load(&context);
                    let saved = interface_settings(&context, STYLE_KEY)?;
                    Ok::<_, AppError>((
                        saved.appearance,
                        Style::from_saved(saved.style.as_deref()),
                        saved.shortcuts,
                        saved.language,
                        saved.reply_language,
                        saved.auto_update,
                        saved.show_resource_usage,
                        refresh,
                        saved.fonts,
                    ))
                })
                .await;
                let value = match result {
                    Ok(Ok((
                        value,
                        style,
                        shortcuts,
                        language,
                        reply_language,
                        auto_update,
                        show_resource_usage,
                        refresh,
                        preferences,
                    ))) => {
                        batch(|| {
                            settings.font_drafts.set(preferences.clone());
                            settings.preferences.install(preferences);
                            settings.preferences.set_style(style);
                        });
                        let language = language
                            .as_deref()
                            .and_then(|json| serde_json::from_str::<String>(json).ok());
                        let language = match language.as_deref() {
                            Some("en") => "en",
                            Some("zh-CN") => "zh-CN",
                            _ => "system",
                        };
                        settings.language.set(Some(language.into()));
                        locale::apply(language);
                        let reply_language = reply_language
                            .as_deref()
                            .and_then(|json| serde_json::from_str::<String>(json).ok());
                        settings.reply_language.set(Some(
                            sanitize_ai_language(reply_language.as_deref())
                                .unwrap_or("en")
                                .into(),
                        ));
                        let auto_update = auto_update.as_deref() != Some("false");
                        settings.auto_update.set(Some(auto_update));
                        let show_resource_usage = show_resource_usage
                            .as_deref()
                            .and_then(|raw| serde_json::from_str::<bool>(raw).ok())
                            .unwrap_or(false);
                        settings.show_resource_usage.set(Some(show_resource_usage));
                        if auto_update {
                            crate::ui::spawn_for(settings.owner, async move {
                                timer(std::time::Duration::from_secs(3)).await;
                                if settings.auto_update.get_untracked() == Some(true)
                                    && !settings.updates.checked()
                                {
                                    settings.updates.check(true);
                                }
                            });
                        }
                        match refresh {
                            Ok(preference) => settings.set_refresh(preference),
                            Err(error) => notice.set(crate::locale::error_message(&error).into()),
                        }
                        if let Some(keys) = shortcuts.as_deref().and_then(stored_shortcuts) {
                            settings.shortcuts.set(keys.clone());
                            settings.shortcut_draft.set(keys);
                        }
                        value.and_then(|json| serde_json::from_str::<String>(&json).ok())
                    }
                    Ok(Err(error)) => {
                        notice.set(crate::locale::error_message(&error).into());
                        None
                    }
                    Err(error) => {
                        notice.set(error.to_string().into());
                        None
                    }
                };
                let value = match appearance(value.as_deref().unwrap_or_default()) {
                    Appearance::Light => "light",
                    Appearance::Dark => "dark",
                    Appearance::System => "system",
                };
                settings.appearance.set(Some(value.into()));
                set_color_scheme(appearance(value));
            });
        });
        settings
    }

    pub(crate) fn dialog(self) -> impl IntoElement {
        dynamic(move || {
            (self.open.get() && !self.updates.needs_uncovered_window()).then(|| self.editor())
        })
    }

    pub(crate) fn check_for_updates(self) {
        self.updates.check(false);
    }

    pub(crate) fn show_resource_usage(self) -> bool {
        self.show_resource_usage.get() == Some(true)
    }

    pub(crate) fn open(self) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.open.get_untracked() {
            self.select_section(Section::General);
            return;
        }
        self.shortcut_draft.set(self.shortcuts.get_untracked());
        if let Some(preference) = self.refresh.get_untracked() {
            self.set_refresh(preference);
        }
        self.select_section(Section::General);
        self.draft.set(None);
        self.error.set(None);
        self.busy.set(true);
        self.open.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || get_proxy_settings(&context)).await;
            self.busy.set(false);
            match result {
                Ok(Ok(settings)) => self.draft.set(Some(settings)),
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn select_section(self, section: Section) {
        let previous = self.section.get_untracked();
        if self.busy.get_untracked() || self.ssh.busy() || self.ai.busy() {
            return;
        }
        if previous != section && (previous == Section::Shortcuts || section == Section::Shortcuts)
        {
            self.error.set(None);
        }
        self.section.set(section);
        if previous == Section::Ssh && section != Section::Ssh {
            self.ssh.dismiss_inline();
        }
        if section == Section::Ssh {
            self.ssh.open();
        }
        if section == Section::Ai {
            self.ai.open();
        }
    }

    fn close(self) {
        if !self.busy.get_untracked() && !self.ssh.busy() && !self.ai.busy() {
            self.ai.close();
            self.section.set(Section::General);
            self.open.set(false);
        }
    }

    fn editor(self) -> impl IntoElement {
        let cancel = move || {
            if self.section.get_untracked() != Section::Ssh || !self.ssh.dismiss_inline() {
                self.close();
            }
        };
        crate::ui::dialog()
            .label(|| t!("settings.title"))
            .on_cancel(cancel)
            .child(crate::ui::dialog_body_with_backdrop(
                view()
                    .p_4()
                    .gap_3()
                    .child(crate::ui::dialog_heading_with_close(
                        || t!("settings.title"),
                        move || self.close(),
                        move || self.busy.get() || self.ssh.busy() || self.ai.busy(),
                    ))
                    .child(
                        view().h(|| px(nsh_core::element::window().height.0 * 0.6)).min_h(px(0.0)).flex_row()
                            .child(
                                view().w(px(176.0)).flex_none().gap_1().pr_2().border_r_1()
                                    .border_color(move || nsh_base::theme().border)
                                    .children(Section::pages().map(|(section, name, icon)| {
                                        button()
                                            .app_class("cursor-pointer disabled:cursor-default h-10 w-full flex-row justify-start items-center gap-2 rounded-md px-3 text-[13px] text-foreground selected:bg-sidebar-accent selected:text-sidebar-accent-foreground focus-visible:border-ring")
                                            .disabled(move || self.busy.get() || self.ssh.busy() || self.ai.busy())
                                            .selected(move || self.section.get() == section)
                                            .child(chrome::icon(icon, 15.0))
                                            .child(text(move || t!(name)))
                                            .on_press(move || self.select_section(section))
                                    })),
                            )
                            .child(dynamic(move || {
                                let section = self.section.get();
                                scroll().flex_1().h_full().min_w(px(0.0))
                                    .child(view().pl_5().pr_2()
                                        .child(dynamic(move || {
                                            (section != Section::Shortcuts)
                                                .then(|| self.error.get())
                                                .flatten()
                                                .map(crate::ui::dialog_error)
                                        }))
                                        .child(match section {
                                            Section::General => self.general().into_element(),
                                            Section::Appearance => self.appearance_controls().into_element(),
                                            Section::Shortcuts => self.shortcut_controls().into_element(),
                                            Section::Ai => self.ai.panel().into_element(),
                                            Section::Network => self.network().into_element(),
                                            Section::Ssh => self.ssh.panel().into_element(),
                                        }))
                            })),
                    ),
                800.0,
                true,
                cancel,
            ))
    }

    fn general(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(self.language_controls())
            .child(self.reply_language_controls())
            .child(heading(|| t!("settings.general.autoRefresh")))
            .child(self.refresh_controls())
            .child(heading(|| t!("settings.general.updates")))
            .child(
                crate::ui::checkbox(
                    || t!("settings.general.autoUpdateCheckbox"),
                    move || self.auto_update.get() == Some(true),
                    move |checked| self.save_auto_update(checked),
                )
                .disabled(move || self.busy.get() || self.auto_update.with(Option::is_none)),
            )
            .child(hint(|| t!("settings.general.updatesHint")))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        chrome::panel_action()
                            .disabled(move || self.updates.busy())
                            .child(text(|| t!("settings.general.checkForUpdates")))
                            .on_press(move || self.check_for_updates()),
                    )
                    .child(self.updates.feedback(true)),
            )
            .child(self.repository_policy_controls())
            .child(heading(|| t!("settings.general.debug")))
            .child(
                crate::ui::checkbox(
                    || t!("settings.general.showResourceUsageCheckbox"),
                    move || self.show_resource_usage.get() == Some(true),
                    move |checked| self.save_show_resource_usage(checked),
                )
                .disabled(move || {
                    self.busy.get() || self.show_resource_usage.with(Option::is_none)
                }),
            )
            .child(hint(|| t!("settings.general.showResourceUsageHint")))
    }

    fn shortcut_controls(self) -> impl IntoElement {
        view()
            .gap_3()
            .max_w(px(480.0))
            .child(text(|| t!("settings.shortcuts.title")).app_class("text-[15px] font-semibold"))
            .child(hint(|| t!("settings.shortcuts.syntax")))
            .children(
                SHORTCUT_LABEL_KEYS
                    .into_iter()
                    .enumerate()
                    .map(|(index, label)| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .child(text(move || t!(label)).flex_1().min_w(px(0.0)))
                            .child(
                                crate::ui::dialog_input()
                                    .w(px(190.0))
                                    .max_w(relative(0.52))
                                    .label(move || t!(label))
                                    .value(move || {
                                        self.shortcut_draft.with(|keys| keys[index].clone())
                                    })
                                    .readonly(self.busy)
                                    .on_change(move |value: &str| {
                                        self.shortcut_draft
                                            .update(|keys| keys[index] = value.to_owned());
                                    }),
                            )
                    }),
            )
            .child(
                view()
                    .gap_1()
                    .child(heading(|| t!("settings.shortcuts.palettePresets")))
                    .child(segments(
                        [
                            ("mod+k", "Mod+K"),
                            ("mod+shift+k", "Mod+Shift+K"),
                            ("mod+alt+k", "Mod+Alt+K"),
                        ],
                        str::to_owned,
                        move |value| self.shortcuts.with(|keys| keys[3] == value),
                        move |_| self.appearance.with(Option::is_none),
                        move |value| self.save_shortcuts(Some(value)),
                    )),
            )
            .child(dynamic(move || {
                self.error.get().map(crate::ui::dialog_error)
            }))
            .child(
                crate::ui::dialog_actions().child(
                    crate::ui::dialog_primary()
                        .child(text(|| t!("settings.shortcuts.save")))
                        .busy(self.busy)
                        .disabled(move || self.appearance.with(Option::is_none))
                        .on_press(move || self.save_shortcuts(None)),
                ),
            )
    }

    fn network(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(heading(|| t!("settings.network.proxy")))
            .child(view().flex_row().gap_2().children([
                (ProxyMode::System, glyph::GLOBE),
                (ProxyMode::Manual, glyph::SETTINGS),
                (ProxyMode::Off, glyph::MONITOR),
            ].map(|(mode, icon)| {
                button()
                    .app_class("cursor-pointer disabled:cursor-default h-[62px] flex-1 items-center justify-center gap-1 rounded-lg border border-input bg-popover text-base hover:border-muted-foreground selected:border-primary selected:bg-accent selected:text-accent-foreground focus-visible:border-ring")
                    .disabled(move || self.busy.get() || self.draft.with(Option::is_none))
                    .selected(move || self.draft.with(|draft| draft.as_ref().is_some_and(|draft| draft.mode == mode)))
                    .child(chrome::icon(icon, 18.0))
                    .child(text(move || t!(proxy_mode_key(mode))))
                    .on_press(move || {
                        let old = self.draft.get_untracked();
                        self.draft.update(|draft| {
                            if let Some(draft) = draft {
                                draft.mode = mode;
                            }
                        });
                        if old != self.draft.get_untracked()
                            && (mode != ProxyMode::Manual || self.draft.with_untracked(|draft| {
                                draft.as_ref().is_some_and(|draft| draft.manual_url.as_ref().is_some_and(|url| !url.trim().is_empty()))
                            }))
                        {
                            self.save();
                        }
                    })
            })))
            .child(dynamic(move || {
                self.draft
                    .with(|draft| {
                        draft
                            .as_ref()
                            .is_some_and(|settings| settings.mode == ProxyMode::Manual)
                    })
                    .then(|| {
                        view().gap_1().child(hint(|| t!("settings.network.manualUrl"))).child(
                        input()
                            .app_class("h-8 rounded-md border border-input bg-background px-2 focus:border-ring")
                            .label(|| t!("settings.network.manualUrl"))
                            .placeholder("http://127.0.0.1:7890")
                            .value(move || {
                                self.draft.with(|draft| {
                                    draft
                                        .as_ref()
                                        .and_then(|settings| settings.manual_url.clone())
                                        .unwrap_or_default()
                                })
                            })
                            .readonly(self.busy)
                            .on_change(move |value: &str| {
                                self.draft.update(|draft| {
                                    if let Some(settings) = draft {
                                        settings.manual_url = Some(value.to_owned());
                                    }
                                })
                            })
                            .on_submit(move |_: &str| self.save()),
                        )
                    })
            }))
            .child(hint(move || {
                self.draft
                    .with(|draft| match draft.as_ref().map(|value| value.mode) {
                        Some(ProxyMode::Manual) => t!("settings.network.modeManualHint"),
                        Some(ProxyMode::Off) => t!("settings.network.modeOffHint"),
                        Some(ProxyMode::System) => t!("settings.network.modeSystemHint"),
                        None => String::new(),
                    })
            }))
            .child(dynamic(move || {
                self.draft.with(|draft| draft.as_ref().is_some_and(|draft| draft.mode == ProxyMode::Manual))
                    .then(|| view().gap_2()
                        .child(hint(|| t!("settings.network.loopbackHint")))
                        .child(chrome::panel_action()
                            .self_start()
                            .child(text(|| t!("settings.saveProxy")))
                            .disabled(self.busy)
                            .on_press(move || self.save())))
            }))
    }

    fn appearance_controls(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(heading(|| t!("settings.appearance.style")))
            .child(
                segments(
                    [
                        (Style::Neutral, "settings.appearance.styleNeutral"),
                        (Style::Radix, "settings.appearance.styleRadix"),
                        (Style::NeutralGlass, "settings.appearance.styleNeutralGlass"),
                        (Style::RadixGlass, "settings.appearance.styleRadixGlass"),
                        (Style::LiquidGlass, "settings.appearance.styleLiquidGlass"),
                    ],
                    |label| t!(label),
                    move |style| self.preferences.style() == style,
                    move |_| self.appearance.with(Option::is_none),
                    move |style| self.save_style(style),
                )
                .flex_wrap()
                .max_w(relative(1.0)),
            )
            .child(heading(|| t!("settings.appearance.theme")))
            .child(segments(
                [
                    ("light", "settings.appearance.themeLight"),
                    ("dark", "settings.appearance.themeDark"),
                    ("system", "settings.appearance.themeSystem"),
                ],
                |label| t!(label),
                move |value| self.appearance.with(|mode| mode.as_deref() == Some(value)),
                move |_| self.busy.get() || self.appearance.with(Option::is_none),
                move |value| self.save_appearance(value.into()),
            ))
            .child(heading(|| t!("settings.appearance.fonts")))
            .child(self.font_row(
                "settings.appearance.uiFont",
                Preference::Sans,
                Preference::SansSize,
                "system-ui",
                "16",
            ))
            .child(self.font_row(
                "settings.appearance.monoFont",
                Preference::Mono,
                Preference::MonoSize,
                DEFAULT_MONO_FAMILY,
                "12",
            ))
    }

    fn font_row(
        self,
        label: &'static str,
        family: Preference,
        size: Preference,
        default_family: &'static str,
        default_size: &'static str,
    ) -> impl IntoElement {
        view()
            .flex_row()
            .gap_2()
            .child(self.font_input(label, family, default_family, 280.0))
            .child(self.font_input("settings.appearance.size", size, default_size, 72.0))
    }

    fn font_input(
        self,
        label: &'static str,
        preference: Preference,
        default: &'static str,
        width: f32,
    ) -> impl IntoElement {
        let save = move || {
            let value = self
                .font_drafts
                .with_untracked(|draft| draft[preference as usize].clone());
            self.save_visual_preference(preference, value);
        };
        view()
            .w(px(width))
            .gap_1()
            .child(hint(move || t!(label)))
            .child(
                surface_field(move || self.busy.get())
                    .label(move || t!(label))
                    .placeholder(default)
                    .value(move || {
                        self.font_drafts
                            .with(|draft| draft[preference as usize].clone())
                    })
                    .on_change(move |value: &str| {
                        self.font_drafts
                            .update(|draft| draft[preference as usize] = value.to_string())
                    })
                    .on_blur(save)
                    .on_key_down(move |event: &KeyEvent| {
                        if event.key.as_ref() == "Enter" {
                            save();
                        }
                    }),
            )
    }

    fn save_visual_preference(self, preference: Preference, value: String) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let value = preference.normalize(&value);
        self.font_drafts
            .update(|draft| draft[preference as usize] = value.clone());
        if untracked(|| self.preferences.value(preference)) == value {
            return;
        }
        self.error.set(None);
        self.busy.set(true);
        let json = serde_json::Value::from(value.as_str()).to_string();
        self.save_app_setting(context, preference.key(), json, move || {
            self.preferences.set(preference, value);
        });
    }

    fn repository_policy_controls(self) -> impl IntoElement {
        dynamic(move || {
            self.repo_policy.get().map(|policy| {
                let selection_label = if policy.repo_offline {
                    "settings.scoped.force"
                } else {
                    "settings.scoped.inherit"
                };
                view()
                    .gap_1()
                    .child(text(|| t!("settings.scoped.offline")))
                    .child(text(policy.label).select_text())
                    .child(
                        crate::ui::select("Repository AI policy", move || {
                            Some(t!(selection_label).into())
                        })
                        .accessibility_label(|| Some(t!("settings.scoped.offline").into()))
                        .items(|| {
                            vec![
                                SelectItem::new("inherit", t!("settings.scoped.inherit")),
                                SelectItem::new("force", t!("settings.scoped.force")),
                            ]
                        })
                        .value(SelectValue::from(if policy.repo_offline {
                            "force"
                        } else {
                            "inherit"
                        }))
                        .disabled(self.busy)
                        .on_change(move |value: &Option<SharedString>| {
                            if let Some(value) = value {
                                self.set_repo_offline(value.as_ref() == "force");
                            }
                        }),
                    )
                    .child(text(move || {
                        if policy.repo_offline || policy.workspace_offline {
                            t!("settings.scoped.local")
                        } else {
                            t!("settings.scoped.online")
                        }
                    }))
            })
        })
    }

    fn set_repo_offline(self, offline: bool) {
        if self.busy.get_untracked()
            || self.repo_policy.with_untracked(|policy| {
                policy
                    .as_ref()
                    .is_none_or(|policy| policy.repo_offline == offline)
            })
        {
            return;
        }
        let Some((context, target)) = self
            .context
            .get_untracked()
            .zip(self.repository.get_untracked())
        else {
            return;
        };
        let request = self.policy_request.get_untracked();
        self.busy.set(true);
        self.error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                RepoPolicy::load(&context, &target)?;
                set_repo_ai_offline(&context, &target.workspace_id, &target.id, offline)?;
                RepoPolicy::load(&context, &target)
            })
            .await;
            self.busy.set(false);
            if self.policy_request.get_untracked() == request {
                self.show_policy_result(result);
            }
        });
    }

    fn show_policy_result(
        self,
        result: Result<Result<RepoPolicy, AppError>, impl std::fmt::Display>,
    ) {
        match result {
            Ok(Ok(policy)) => self.repo_policy.set(Some(policy)),
            Ok(Err(error)) => self
                .error
                .set(Some(crate::locale::error_message(&error).into())),
            Err(error) => self.error.set(Some(error.to_string().into())),
        }
    }

    fn language_controls(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(heading(|| t!("settings.general.uiLanguage")))
            .child(segments(
                [
                    ("system", "settings.appearance.themeSystem"),
                    ("en", "English"),
                    ("zh-CN", "中文"),
                ],
                |label| {
                    if label == "settings.appearance.themeSystem" {
                        t!(label)
                    } else {
                        label.to_owned()
                    }
                },
                move |value| {
                    self.language
                        .with(|current| current.as_deref() == Some(value))
                },
                move |_| self.busy.get() || self.language.with(Option::is_none),
                move |value| {
                    self.save_language(LANGUAGE_KEY, value.into(), move |saved| {
                        locale::apply(&saved);
                        self.language.set(Some(saved));
                    })
                },
            ))
            .child(hint(|| t!("settings.general.uiLanguageHint")))
    }

    fn reply_language_controls(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(heading(|| t!("settings.general.aiLanguage")))
            .child(segments(
                REPLY_LANGUAGES,
                str::to_owned,
                move |value| {
                    self.reply_language
                        .with(|current| current.as_deref() == Some(value))
                },
                move |_| self.busy.get() || self.reply_language.with(Option::is_none),
                move |value| {
                    self.save_language(REPLY_LANGUAGE_KEY, value.into(), move |saved| {
                        self.reply_language.set(Some(saved))
                    })
                },
            ))
            .child(hint(|| t!("settings.general.aiLanguageHint")))
    }

    fn save_language(
        self,
        key: &'static str,
        language: SharedString,
        applied: impl FnOnce(SharedString) + 'static,
    ) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let json = serde_json::Value::from(language.as_ref()).to_string();
        self.save_app_setting(context, key, json, move || applied(language));
    }

    fn refresh_controls(self) -> impl IntoElement {
        view()
            .gap_1()
            .child(
                crate::ui::checkbox(
                    || t!("settings.general.autoRefreshCheckbox"),
                    move || self.refresh_enabled.get(),
                    move |checked| {
                        self.refresh_enabled.set(checked);
                        self.save_refresh();
                    },
                )
                .disabled(move || self.busy.get() || self.refresh.with(Option::is_none)),
            )
            .child(hint(|| t!("settings.general.autoRefreshHint")))
            .child(hint(|| t!("settings.general.autoRefreshIntervalLabel")))
            .child(
                surface_field(move || self.busy.get() || !self.refresh_enabled.get())
                    .label(|| t!("settings.general.autoRefreshIntervalLabel"))
                    .value(self.refresh_minutes)
                    .on_change(move |raw: &str| self.refresh_minutes.set(raw.to_owned()))
                    .on_submit(move |_: &str| self.save_refresh())
                    .on_blur(move || {
                        if self.refresh.with_untracked(|value| {
                            value.is_some_and(|value| {
                                value.minutes.to_string() != self.refresh_minutes.get_untracked()
                            })
                        }) {
                            self.save_refresh();
                        }
                    })
                    .w(px(160.0)),
            )
            .child(hint(|| t!("settings.general.autoRefreshIntervalHint")))
    }

    fn set_refresh(self, preference: auto_refresh::Preference) {
        self.refresh_enabled.set(preference.enabled);
        self.refresh_minutes.set(preference.minutes.to_string());
        self.refresh.set(Some(preference));
    }

    fn save_auto_update(self, enabled: bool) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || self.auto_update.get_untracked() == Some(enabled) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        self.save_app_setting(context, AUTO_UPDATE_KEY, enabled.to_string(), move || {
            self.auto_update.set(Some(enabled));
        });
    }

    fn save_show_resource_usage(self, enabled: bool) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || self.show_resource_usage.get_untracked() == Some(enabled) {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        self.save_app_setting(
            context,
            SHOW_RESOURCE_USAGE_KEY,
            enabled.to_string(),
            move || {
                self.show_resource_usage.set(Some(enabled));
            },
        );
    }

    fn save_refresh(self) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || self.refresh.with_untracked(Option::is_none) {
            return;
        }
        let preference = auto_refresh::Preference {
            enabled: self.refresh_enabled.get_untracked(),
            minutes: self
                .refresh_minutes
                .with_untracked(|raw| auto_refresh::minutes(raw)),
        };
        self.busy.set(true);
        self.error.set(None);
        self.run_save(
            move || auto_refresh::save(&context, preference),
            move |()| {
                self.set_refresh(preference);
                self.notice.set(t!("settings.refreshSaved").into());
            },
        );
    }

    fn save_shortcuts(self, palette_preset: Option<&str>) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let keys = if let Some(preset) = palette_preset {
            let mut keys = self.shortcuts.get_untracked();
            keys[3] = preset.to_owned();
            keys
        } else {
            self.shortcut_draft
                .get_untracked()
                .map(|key| key.trim().to_owned())
        };
        if let Err((message, label)) = validate_shortcuts(&keys) {
            let action = t!(label);
            self.error.set(Some(t!(message, action = action).into()));
            return;
        }
        let save_preset_only = palette_preset.is_some();
        let json = serde_json::Value::from(keys.to_vec()).to_string();
        self.busy.set(true);
        self.error.set(None);
        self.save_app_setting(context, SHORTCUTS_KEY, json, move || {
            if save_preset_only {
                self.shortcut_draft
                    .update(|draft| draft[3].clone_from(&keys[3]));
            } else {
                self.shortcut_draft.set(keys.clone());
            }
            self.shortcuts.set(keys);
            self.notice.set(t!("settings.shortcuts.saved").into());
        });
    }

    fn save_appearance(self, value: SharedString) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let json = serde_json::Value::from(value.as_ref()).to_string();
        self.save_app_setting(context, APPEARANCE_KEY, json, move || {
            set_color_scheme(appearance(&value));
            self.appearance.set(Some(value));
        });
    }

    fn save_style(self, style: Style) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || untracked(|| self.preferences.style()) == style {
            return;
        }
        let json = serde_json::to_string(&style).expect("style names serialize as strings");
        self.busy.set(true);
        self.error.set(None);
        self.save_app_setting(context, STYLE_KEY, json, move || {
            self.preferences.set_style(style);
            self.notice.set(t!("settings.appearance.saved").into());
        });
    }

    fn save(self) {
        let Some((context, draft)) = self.context.get_untracked().zip(self.draft.get_untracked())
        else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        self.run_save(
            move || set_proxy_settings(&context, draft),
            move |settings| {
                self.draft.set(Some(settings));
                self.notice.set(t!("settings.network.saved").into());
            },
        );
    }

    fn save_app_setting(
        self,
        context: AppContext,
        key: &'static str,
        json: String,
        saved: impl FnOnce() + 'static,
    ) {
        self.run_save(
            move || context.set_app_setting(key, &json),
            move |()| saved(),
        );
    }

    fn run_save<T: Send + 'static>(
        self,
        write: impl FnOnce() -> Result<T, AppError> + Send + 'static,
        saved: impl FnOnce(T) + 'static,
    ) {
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(write).await;
            self.busy.set(false);
            match result {
                Ok(Ok(value)) => saved(value),
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }
}
