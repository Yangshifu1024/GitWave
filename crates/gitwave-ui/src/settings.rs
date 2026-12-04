use gitwave_core::{
    application::{
        AppContext, auto_refresh, get_proxy_settings, set_proxy_settings,
        use_cases::{get_workspace, set_repo_ai_offline},
    },
    domain::{
        app_settings::{ProxyMode, ProxySettings},
        error::AppError,
        workspace::RepoRef,
    },
    infrastructure::{ai::sanitize_ai_language, persistence::AppSettingsRepository},
};
use nsh_base::{SelectItem, SelectValue, button, dialog};
use nsh_core::{
    element::{input, set_color_scheme},
    keymap::Keystroke,
    platform::Appearance,
    prelude::*,
    runtime::{UpdatePromptOptions, prompt_for_update},
    t,
};

use crate::{
    ai_preview::REPLY_LANGUAGE_KEY,
    appearance::{Preference, Preferences},
    chrome::{self, glyph},
    locale,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Ai,
    Network,
    Ssh,
}

impl Section {
    fn pages() -> [(Self, &'static str, &'static str); 5] {
        [
            (Self::General, "settings.sections.general", glyph::SETTINGS),
            (
                Self::Appearance,
                "settings.sections.appearance",
                glyph::MONITOR,
            ),
            (Self::Ai, "ai.title", glyph::SPARKLES),
            (Self::Network, "settings.sections.network", glyph::GLOBE),
            (Self::Ssh, "settings.sections.ssh", glyph::KEY),
        ]
    }
}

pub(crate) fn heading(title: impl Fn() -> String + 'static) -> impl IntoElement {
    text(title).app_class("pt-1 text-[12px] text-chrome-secondary")
}

fn hint(title: impl Fn() -> String + 'static) -> impl IntoElement {
    text(title).app_class("text-[12px] text-muted-foreground")
}

pub(crate) const APPEARANCE_KEY: &str = "gitwave-theme";
pub(crate) const AUTO_UPDATE_KEY: &str = "auto_update";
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

pub(crate) const SHORTCUTS_KEY: &str = "nsh.shortcuts";
pub(crate) const REFRESH_SHORTCUT: &str = "mod+r";
pub(crate) const LEGACY_SETTINGS_SHORTCUT: &str = "mod+,";
pub(crate) const DEFAULT_SHORTCUTS: [&str; 4] = ["mod+1", "mod+2", "mod+shift+s", "mod+k"];
const SHORTCUT_LABELS: [&str; 4] = [
    "Show History",
    "Show Changes",
    "Open Settings",
    "Open Command Palette",
];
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

fn validate_shortcuts(values: &[String; 4]) -> Result<(), String> {
    let mut used = std::collections::HashSet::new();
    // Refresh uses the workbench's fixed binding.
    used.insert(Keystroke::parse(REFRESH_SHORTCUT, os()).expect("refresh shortcut"));
    for (label, value) in SHORTCUT_LABELS.into_iter().zip(values) {
        let key = Keystroke::parse(value, os()).map_err(|error| format!("{label}: {error}"))?;
        if let Some(reason) = key.reserved(os()) {
            return Err(format!(
                "Choose another shortcut for {label}, because {reason}."
            ));
        }
        let modifiers = key.modifiers;
        if !(modifiers.ctrl || modifiers.cmd || modifiers.alt) {
            return Err(format!("{label} requires Ctrl, Command, or Alt."));
        }
        if !used.insert(key) {
            return Err(format!("The shortcut for {label} is already assigned."));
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
    checking_updates: Signal<bool>,
    checked_updates: Signal<bool>,
    pub(crate) refresh: Signal<Option<auto_refresh::Preference>>,
    refresh_enabled: Signal<bool>,
    refresh_minutes: Signal<String>,
    pub(crate) shortcuts: Signal<[String; 4]>,
    shortcut_draft: Signal<[String; 4]>,
    ssh: crate::ssh_settings::SshSettings,
    section: Signal<Section>,
    preferences: Preferences,
    font_drafts: Signal<[String; 5]>,
    ai: crate::ai_settings::AiSettings,
    workspaces: Signal<Vec<gitwave_core::domain::workspace::Workspace>>,
    workspace: Signal<Option<SharedString>>,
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
        workspaces: Signal<Vec<gitwave_core::domain::workspace::Workspace>>,
        workspace: Signal<Option<SharedString>>,
        preferences: Preferences,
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
            checking_updates: signal(false),
            checked_updates: signal(false),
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
            workspaces,
            workspace,
        };
        effect(move || {
            let open = settings.open.get();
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
                    let storage = context
                        .app_settings
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let mut preferences = [const { String::new() }; 5];
                    for preference in Preference::ALL {
                        let raw = storage
                            .get(preference.key())?
                            .and_then(|json| serde_json::from_str::<String>(&json).ok())
                            .unwrap_or_default();
                        preferences[preference as usize] = preference.normalize(&raw);
                    }
                    Ok::<_, gitwave_core::domain::error::AppError>((
                        storage.get(APPEARANCE_KEY)?,
                        storage.get(SHORTCUTS_KEY)?,
                        storage.get(locale::LANGUAGE_KEY)?,
                        storage.get(REPLY_LANGUAGE_KEY)?,
                        storage.get(AUTO_UPDATE_KEY)?,
                        refresh,
                        preferences,
                    ))
                })
                .await;
                let value = match result {
                    Ok(Ok((
                        value,
                        shortcuts,
                        language,
                        reply_language,
                        auto_update,
                        refresh,
                        preferences,
                    ))) => {
                        settings.font_drafts.set(preferences.clone());
                        settings.preferences.install(preferences);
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
                        if auto_update {
                            crate::ui::spawn_for(settings.owner, async move {
                                timer(std::time::Duration::from_secs(3)).await;
                                if settings.auto_update.get_untracked() == Some(true)
                                    && !settings.checked_updates.get_untracked()
                                {
                                    settings.check_updates(true);
                                }
                            });
                        }
                        match refresh {
                            Ok(preference) => settings.set_refresh(preference),
                            Err(error) => notice.set(error.to_string().into()),
                        }
                        if let Some(keys) = shortcuts.as_deref().and_then(stored_shortcuts) {
                            settings.shortcuts.set(keys.clone());
                            settings.shortcut_draft.set(keys);
                        }
                        value.and_then(|json| serde_json::from_str::<String>(&json).ok())
                    }
                    Ok(Err(error)) => {
                        notice.set(error.to_string().into());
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
        dynamic(move || self.open.get().then(|| self.editor()))
    }

    pub(crate) fn check_for_updates(self) {
        self.check_updates(false);
    }

    fn check_updates(self, quiet: bool) {
        if self.checking_updates.get_untracked() {
            return;
        }
        self.checking_updates.set(true);
        self.checked_updates.set(true);
        crate::ui::spawn_for(self.owner, async move {
            prompt_for_update(UpdatePromptOptions::default().quiet(quiet)).await;
            self.checking_updates.set(false);
        });
    }

    pub(crate) fn open(self) {
        self.open_section(Section::General);
    }

    pub(crate) fn open_ai(self) {
        self.open_section(Section::Ai);
    }

    fn open_section(self, section: Section) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.open.get_untracked() {
            self.select_section(section);
            return;
        }
        self.shortcut_draft.set(self.shortcuts.get_untracked());
        if let Some(preference) = self.refresh.get_untracked() {
            self.set_refresh(preference);
        }
        self.select_section(section);
        self.draft.set(None);
        self.error.set(None);
        self.busy.set(true);
        self.open.set(true);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || get_proxy_settings(&context)).await;
            self.busy.set(false);
            match result {
                Ok(Ok(settings)) => self.draft.set(Some(settings)),
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn select_section(self, section: Section) {
        let previous = self.section.get_untracked();
        if self.busy.get_untracked() || self.ssh.busy() || self.ai.busy() {
            return;
        }
        self.section.set(section);
        if previous == Section::Ssh && section != Section::Ssh {
            self.ssh.dismiss_inline();
        }
        if section == Section::Ssh {
            self.ssh.open();
        }
        if section == Section::Ai {
            let Some(id) = self.workspace.get_untracked() else {
                return;
            };
            if let Some(name) = self.workspaces.with_untracked(|workspaces| {
                workspaces
                    .iter()
                    .find(|workspace| workspace.id == id.as_ref())
                    .map(|workspace| workspace.name.clone())
            }) {
                self.ai.open(id, name);
            }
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
        dialog()
            .label(|| t!("settings.title"))
            .on_cancel(move || {
                if self.section.get_untracked() != Section::Ssh || !self.ssh.dismiss_inline() {
                    self.close();
                }
            })
            .child(crate::ui::dialog_body(
                view()
                    .h(px(542.0))
                    .max_h(relative(0.88))
                    .p_4()
                    .gap_2()
                    .child(
                        view().flex_row().items_center().justify_between()
                            .child(text(|| t!("settings.title")).app_class("text-base font-semibold"))
                            .child(chrome::title_action().h(px(20.0)).px_0()
                                .accessibility_label(|| Some(t!("common.close").into()))
                                .disabled(move || self.busy.get() || self.ssh.busy() || self.ai.busy())
                                .child(chrome::icon(glyph::CLOSE, 15.0))
                                .on_press(move || self.close())),
                    )
                    .child(
                        view().h(px(480.0)).min_h(px(0.0)).flex_row()
                            .child(
                                view().w(px(176.0)).flex_none().gap_1().pr_2().border_r_1()
                                    .border_color(move || nsh_base::theme().border)
                                    .children(Section::pages().map(|(section, name, icon)| {
                                        button()
                                            .app_class("h-10 w-full flex-row justify-start items-center gap-2 rounded-md px-3 text-[13px] focus-visible:border-ring")
                                            .bg(move || {
                                                if self.section.get() == section {
                                                    nsh_base::theme().color("sidebar-selection").unwrap_or(nsh_base::theme().sidebar_accent)
                                                } else {
                                                    AdaptiveColor::TRANSPARENT
                                                }
                                            })
                                            .text_color(move || {
                                                if self.section.get() == section {
                                                    nsh_base::theme().primary
                                                } else {
                                                    nsh_base::theme().foreground
                                                }
                                            })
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
                                        .child(dynamic(move || self.error.get().map(|error| text(error).app_class("text-destructive"))))
                                        .child(match section {
                                            Section::General => self.general().into_element(),
                                            Section::Appearance => self.appearance_controls().into_element(),
                                            Section::Ai => self.ai.panel().into_element(),
                                            Section::Network => self.network().into_element(),
                                            Section::Ssh => self.ssh.panel().into_element(),
                                        }))
                            })),
                    ),
                800.0,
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
                chrome::panel_action()
                    .self_start()
                    .disabled(self.checking_updates)
                    .child(text(move || {
                        if self.checking_updates.get() {
                            t!("settings.general.checking")
                        } else {
                            t!("settings.general.checkForUpdates")
                        }
                    }))
                    .on_press(move || self.check_for_updates()),
            )
            .child(heading(|| t!("settings.scoped.chord")))
            .child(segments(
                [
                    ("mod+k", "Mod+K"),
                    ("mod+shift+k", "Mod+Shift+K"),
                    ("mod+alt+k", "Mod+Alt+K"),
                ],
                str::to_owned,
                move |value| self.shortcuts.with(|keys| keys[3] == value),
                move || self.busy.get(),
                move |value| {
                    self.shortcut_draft.set(self.shortcuts.get_untracked());
                    self.shortcut_draft
                        .update(|keys| keys[3] = value.to_string());
                    self.save_shortcuts();
                },
            ))
            .child(self.repository_policy_controls())
            .child(self.shortcut_controls())
    }

    fn shortcut_controls(self) -> impl IntoElement {
        view()
            .gap_2()
            .child(heading(|| t!("settings.shortcuts.title")))
            .children(
                SHORTCUT_LABEL_KEYS
                    .into_iter()
                    .enumerate()
                    .map(|(index, label)| {
                        view().gap_1().child(hint(move || t!(label))).child(
                            input()
                                .label(move || t!(label))
                                .value(move || self.shortcut_draft.with(|keys| keys[index].clone()))
                                .readonly(self.busy)
                                .on_change(move |value: &str| {
                                    self.shortcut_draft
                                        .update(|keys| keys[index] = value.to_owned());
                                }),
                        )
                    }),
            )
            .child(
                chrome::panel_action()
                    .self_start()
                    .child(text(|| t!("settings.shortcuts.save")))
                    .disabled(move || self.busy.get() || self.appearance.with(Option::is_none))
                    .on_press(move || self.save_shortcuts()),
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
                    .app_class("h-[62px] flex-1 items-center justify-center gap-1 rounded-lg border border-input bg-popover text-base hover:border-muted-foreground selected:border-primary selected:bg-history-selection focus-visible:border-ring")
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
            .child(heading(|| t!("settings.appearance.theme")))
            .child(segments(
                [
                    ("light", "settings.appearance.themeLight"),
                    ("dark", "settings.appearance.themeDark"),
                    ("system", "settings.appearance.themeSystem"),
                ],
                |label| t!(label),
                move |value| self.appearance.with(|mode| mode.as_deref() == Some(value)),
                move || self.busy.get() || self.appearance.with(Option::is_none),
                move |value| self.save_appearance(value.into()),
            ))
            .child(heading(|| t!("settings.appearance.colorPalette")))
            .child(segments(
                [("native-blue", "Native Blue"), ("tide", "Tide Studio")],
                str::to_owned,
                move |value| self.preferences.value(Preference::Palette) == value,
                move || self.busy.get(),
                move |value| self.save_visual_preference(Preference::Palette, value.to_string()),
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
                "GitWave Roboto Mono",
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
                input()
                    .app_class(
                        "h-8 rounded-md border border-input bg-sidebar px-2 focus:border-ring",
                    )
                    .label(move || t!(label))
                    .placeholder(default)
                    .value(move || {
                        self.font_drafts
                            .with(|draft| draft[preference as usize].clone())
                    })
                    .readonly(self.busy)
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
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                context
                    .app_settings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .set(preference.key(), &json)
            })
            .await;
            self.busy.set(false);
            match result {
                Ok(Ok(())) => self.preferences.set(preference, value),
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn repository_policy_controls(self) -> impl IntoElement {
        dynamic(move || {
            self.repo_policy.get().map(|policy| {
                view()
                    .gap_1()
                    .child(text(|| t!("settings.scoped.offline")))
                    .child(text(policy.label).select_text())
                    .child(
                        crate::ui::select("Repository AI policy", move || {
                            let key = if policy.repo_offline {
                                "settings.scoped.force"
                            } else {
                                "settings.scoped.inherit"
                            };
                            Some(t!(key).into())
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
            Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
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
                move || self.busy.get() || self.language.with(Option::is_none),
                move |value| {
                    self.save_language(locale::LANGUAGE_KEY, value.into(), move |saved| {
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
                move || self.busy.get() || self.reply_language.with(Option::is_none),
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
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                context
                    .app_settings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .set(key, &json)
            })
            .await;
            self.busy.set(false);
            match result {
                Ok(Ok(())) => applied(language),
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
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
                input()
                    .app_class(
                        "h-8 rounded-md border border-input bg-sidebar px-2 focus:border-ring",
                    )
                    .label(|| t!("settings.general.autoRefreshIntervalLabel"))
                    .value(self.refresh_minutes)
                    .readonly(move || self.busy.get() || !self.refresh_enabled.get())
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
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                context
                    .app_settings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .set(AUTO_UPDATE_KEY, if enabled { "true" } else { "false" })
            })
            .await;
            self.busy.set(false);
            match result {
                Ok(Ok(())) => self.auto_update.set(Some(enabled)),
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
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
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || auto_refresh::save(&context, preference)).await;
            self.busy.set(false);
            match result {
                Ok(Ok(())) => {
                    self.set_refresh(preference);
                    self.notice.set(t!("settings.refreshSaved").into());
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn save_shortcuts(self) {
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let keys = self
            .shortcut_draft
            .get_untracked()
            .map(|key| key.trim().to_owned());
        if let Err(error) = validate_shortcuts(&keys) {
            self.error.set(Some(error.into()));
            return;
        }
        let json = serde_json::Value::from(keys.to_vec()).to_string();
        self.busy.set(true);
        self.error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                context
                    .app_settings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .set(SHORTCUTS_KEY, &json)
            })
            .await;
            self.busy.set(false);
            match result {
                Ok(Ok(())) => {
                    self.shortcuts.set(keys.clone());
                    self.shortcut_draft.set(keys);
                    self.notice.set(t!("settings.shortcuts.saved").into());
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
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
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || {
                context
                    .app_settings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .set(APPEARANCE_KEY, &json)
            })
            .await;
            self.busy.set(false);
            match result {
                Ok(Ok(())) => {
                    set_color_scheme(appearance(&value));
                    self.appearance.set(Some(value));
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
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
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || set_proxy_settings(&context, draft)).await;
            self.busy.set(false);
            match result {
                Ok(Ok(settings)) => {
                    self.draft.set(Some(settings));
                    self.notice.set(t!("settings.network.saved").into());
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }
}

fn segments<const N: usize>(
    choices: [(&'static str, &'static str); N],
    label: impl Fn(&str) -> String + Copy + 'static,
    selected: impl Fn(&str) -> bool + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    select: impl Fn(&'static str) + Copy + 'static,
) -> impl IntoElement {
    view().flex_row().self_start().items_center()
        .app_class("rounded-md border border-border bg-popover p-0.5")
        .children(choices.map(|(value, name)| {
            button().app_class("h-7 rounded-sm px-3 hover:bg-popover selected:bg-sidebar-selection focus-visible:border-ring")
                .selected(move || selected(value))
                .disabled(disabled)
                .child(text(move || label(name)))
                .on_press(move || select(value))
        }))
}
