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

use crate::{ai_preview::REPLY_LANGUAGE_KEY, locale};

pub(crate) const APPEARANCE_KEY: &str = "gitwave-theme";
pub(crate) const AUTO_UPDATE_KEY: &str = "auto_update";
const REPLY_LANGUAGES: [(&str, &str); 4] = [
    ("en", "English"),
    ("zh", "简体中文"),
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
    ssh_open: Signal<bool>,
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
            ssh_open: signal(false),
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
                    Ok::<_, gitwave_core::domain::error::AppError>((
                        storage.get(APPEARANCE_KEY)?,
                        storage.get(SHORTCUTS_KEY)?,
                        storage.get(locale::LANGUAGE_KEY)?,
                        storage.get(REPLY_LANGUAGE_KEY)?,
                        storage.get(AUTO_UPDATE_KEY)?,
                        refresh,
                    ))
                })
                .await;
                let value = match result {
                    Ok(Ok((value, shortcuts, language, reply_language, auto_update, refresh))) => {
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

    pub(crate) fn controls(self) -> impl IntoElement {
        view()
            .flex_row()
            .gap_1()
            .child(
                button()
                    .child(text(|| t!("settings.title")))
                    .disabled(move || self.context.with(Option::is_none))
                    .on_press(move || self.open()),
            )
            .child(
                button()
                    .child(text(|| t!("menu.file.checkUpdates.label")))
                    .disabled(self.checking_updates)
                    .on_press(move || self.check_for_updates()),
            )
            .child(dynamic(move || self.open.get().then(|| self.editor())))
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
        let Some(context) = self.context.get_untracked() else {
            return;
        };
        if self.open.get_untracked() {
            return;
        }
        self.shortcut_draft.set(self.shortcuts.get_untracked());
        if let Some(preference) = self.refresh.get_untracked() {
            self.set_refresh(preference);
        }
        self.ssh_open.set(false);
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

    fn close(self) {
        if !self.busy.get_untracked() && !self.ssh.busy() {
            self.open.set(false);
        }
    }

    fn editor(self) -> impl IntoElement {
        dialog()
            .label(|| t!("settings.title"))
            .on_cancel(move || {
                if !self.ssh_open.get_untracked() || !self.ssh.dismiss_inline() {
                    self.close();
                }
            })
            .child(crate::ui::dialog_body(
                dynamic(move || {
                    if self.ssh_open.get() {
                        self.ssh
                            .panel(move || self.ssh_open.set(false))
                            .into_element()
                    } else {
                        self.preferences().into_element()
                    }
                }),
                460.0,
            ))
    }

    fn preferences(self) -> impl IntoElement {
        view()
            .p_4()
            .gap_3()
            .child(text(|| t!("settings.title")))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(view().flex_1().child(self.language_controls()))
                    .child(view().flex_1().child(self.reply_language_controls())),
            )
            .child(self.repository_policy_controls())
            .child(
                crate::ui::select("Appearance", move || {
                    self.appearance.get().map(|value| match appearance(&value) {
                        Appearance::Light => t!("settings.appearance.themeLight").into(),
                        Appearance::Dark => t!("settings.appearance.themeDark").into(),
                        Appearance::System => t!("settings.appearance.themeSystem").into(),
                    })
                })
                .accessibility_label(|| Some(t!("settings.sections.appearance").into()))
                .items(|| {
                    vec![
                        SelectItem::new("system", t!("settings.appearance.themeSystem")),
                        SelectItem::new("light", t!("settings.appearance.themeLight")),
                        SelectItem::new("dark", t!("settings.appearance.themeDark")),
                    ]
                })
                .value(move || SelectValue::from(self.appearance.get()))
                .disabled(move || self.busy.get() || self.appearance.with(Option::is_none))
                .on_change(move |value: &Option<SharedString>| {
                    if let Some(value) = value {
                        self.save_appearance(value.clone());
                    }
                }),
            )
            .child(self.refresh_controls())
            .child(
                crate::ui::checkbox(
                    || t!("settings.general.autoUpdateCheckbox"),
                    move || self.auto_update.get() == Some(true),
                    move |checked| self.save_auto_update(checked),
                )
                .disabled(move || self.busy.get() || self.auto_update.with(Option::is_none)),
            )
            .child(text(|| t!("settings.network.proxy")))
            .child(dynamic(move || self.error.get().map(text)))
            .child(
                crate::ui::select("Proxy mode", move || {
                    self.draft.with(|draft| {
                        draft
                            .as_ref()
                            .map(|settings| t!(proxy_mode_key(settings.mode)).into())
                    })
                })
                .accessibility_label(|| Some(t!("settings.network.proxy").into()))
                .items(|| {
                    vec![
                        SelectItem::new("system", t!(proxy_mode_key(ProxyMode::System))),
                        SelectItem::new("manual", t!(proxy_mode_key(ProxyMode::Manual))),
                        SelectItem::new("off", t!(proxy_mode_key(ProxyMode::Off))),
                    ]
                })
                .value(move || {
                    SelectValue::from(self.draft.with(|draft| {
                        draft.as_ref().map(|settings| {
                            SharedString::from(match settings.mode {
                                ProxyMode::System => "system",
                                ProxyMode::Manual => "manual",
                                ProxyMode::Off => "off",
                            })
                        })
                    }))
                })
                .disabled(move || self.busy.get() || self.draft.with(Option::is_none))
                .on_change(move |value: &Option<SharedString>| {
                    self.draft.update(|draft| {
                        if let Some(settings) = draft {
                            settings.mode = match value.as_deref() {
                                Some("manual") => ProxyMode::Manual,
                                Some("off") => ProxyMode::Off,
                                _ => ProxyMode::System,
                            };
                        }
                    })
                }),
            )
            .child(dynamic(move || {
                self.draft
                    .with(|draft| {
                        draft
                            .as_ref()
                            .is_some_and(|settings| settings.mode == ProxyMode::Manual)
                    })
                    .then(|| {
                        input()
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
                    })
            }))
            .child(text(|| t!("settings.shortcuts.title")))
            .children(
                SHORTCUT_LABEL_KEYS
                    .into_iter()
                    .enumerate()
                    .map(|(index, label)| {
                        view().gap_1().child(text(move || t!(label))).child(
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
                button()
                    .child(text(|| t!("settings.shortcuts.save")))
                    .disabled(move || self.busy.get() || self.appearance.with(Option::is_none))
                    .on_press(move || self.save_shortcuts()),
            )
            .child(
                button()
                    .child(text(|| t!("settings.sections.ssh")))
                    .disabled(self.busy)
                    .on_press(move || {
                        self.ssh_open.set(true);
                        self.ssh.open();
                    }),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(
                        button()
                            .child(text(|| t!("settings.saveProxy")))
                            .disabled(move || self.busy.get() || self.draft.with(Option::is_none))
                            .on_press(move || self.save()),
                    )
                    .child(
                        button()
                            .child(text(|| t!("common.close")))
                            .disabled(self.busy)
                            .on_press(move || self.close()),
                    ),
            )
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
            .gap_1()
            .child(text(|| t!("settings.general.uiLanguage")))
            .child(
                crate::ui::select("UI language", move || {
                    self.language.get().map(|value| match value.as_ref() {
                        "en" => "English".into(),
                        "zh-CN" => "简体中文".into(),
                        _ => t!("settings.appearance.themeSystem").into(),
                    })
                })
                .accessibility_label(|| Some(t!("settings.general.uiLanguage").into()))
                .items(|| {
                    vec![
                        SelectItem::new("system", t!("settings.appearance.themeSystem")),
                        SelectItem::new("en", "English"),
                        SelectItem::new("zh-CN", "简体中文"),
                    ]
                })
                .value(move || SelectValue::from(self.language.get()))
                .disabled(move || self.busy.get() || self.language.with(Option::is_none))
                .on_change(move |language: &Option<SharedString>| {
                    if let Some(language) = language
                        .as_ref()
                        .filter(|language| matches!(language.as_ref(), "system" | "en" | "zh-CN"))
                    {
                        self.save_language(
                            locale::LANGUAGE_KEY,
                            language.clone(),
                            move |language| {
                                locale::apply(&language);
                                self.language.set(Some(language));
                            },
                        );
                    }
                }),
            )
    }

    fn reply_language_controls(self) -> impl IntoElement {
        view()
            .gap_1()
            .child(text(|| t!("settings.general.aiLanguage")))
            .child(
                crate::ui::select("AI language", move || {
                    self.reply_language.with(|selected| {
                        let selected = selected.as_deref()?;
                        REPLY_LANGUAGES
                            .into_iter()
                            .find_map(|(value, label)| (value == selected).then(|| label.into()))
                    })
                })
                .accessibility_label(|| Some(t!("settings.general.aiLanguage").into()))
                .items(
                    REPLY_LANGUAGES
                        .map(|(value, label)| SelectItem::new(value, label))
                        .to_vec(),
                )
                .value(move || SelectValue::from(self.reply_language.get()))
                .disabled(move || self.busy.get() || self.reply_language.with(Option::is_none))
                .on_change(move |language: &Option<SharedString>| {
                    if let Some(language) = sanitize_ai_language(language.as_deref()) {
                        self.save_language(REPLY_LANGUAGE_KEY, language.into(), move |value| {
                            self.reply_language.set(Some(value))
                        });
                    }
                }),
            )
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
                    move |checked| self.refresh_enabled.set(checked),
                )
                .disabled(move || self.busy.get() || self.refresh.with(Option::is_none)),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text(|| t!("settings.general.autoRefreshIntervalLabel")))
                    .child(
                        input()
                            .label(|| t!("settings.general.autoRefreshIntervalLabel"))
                            .value(self.refresh_minutes)
                            .readonly(move || self.busy.get() || !self.refresh_enabled.get())
                            .on_change(move |raw: &str| self.refresh_minutes.set(raw.to_owned()))
                            .w(px(80.0)),
                    )
                    .child(
                        button()
                            .child(text(|| t!("settings.saveRefresh")))
                            .disabled(move || self.busy.get() || self.refresh.with(Option::is_none))
                            .on_press(move || self.save_refresh()),
                    ),
            )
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
                Ok(Ok(_)) => {
                    self.notice.set("Network settings saved".into());
                    self.open.set(false);
                }
                Ok(Err(error)) => self.error.set(Some(error.to_string().into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }
}
