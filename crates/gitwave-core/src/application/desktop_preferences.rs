//! Stored desktop preferences and the defaults shared with profile migration.

use super::AppContext;
use crate::{domain::error::Result, infrastructure::persistence::AppSettingsRepository};

pub const APPEARANCE_KEY: &str = "gitwave-theme";
pub const AUTO_UPDATE_KEY: &str = "auto_update";
pub const LANGUAGE_KEY: &str = "gitwave.language";
pub const REPLY_LANGUAGE_KEY: &str = "gitwave.aiLanguage";
pub const SHORTCUTS_KEY: &str = "nsh.shortcuts";
pub const DEFAULT_SHORTCUTS: [&str; 4] = ["mod+1", "mod+2", "mod+shift+s", "mod+k"];
pub const TERMINAL_KEY: &str = "gitwave.externalTool.terminal";
pub const EDITOR_KEY: &str = "gitwave.externalTool.editor";
pub const LAYOUT_KEY: &str = "nsh.workbench_layout";

impl AppContext {
    pub fn app_setting(&self, key: &str) -> Result<Option<String>> {
        self.app_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
    }

    pub fn set_app_setting(&self, key: &str, value_json: &str) -> Result<()> {
        self.app_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set(key, value_json)
    }
}

#[derive(Clone, Copy)]
pub enum FontPreference {
    Sans,
    SansSize,
    Mono,
    MonoSize,
}

impl FontPreference {
    pub const ALL: [Self; 4] = [Self::Sans, Self::SansSize, Self::Mono, Self::MonoSize];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Sans => "gitwave-font-sans",
            Self::SansSize => "gitwave-font-sans-size",
            Self::Mono => "gitwave-font-mono",
            Self::MonoSize => "gitwave-font-mono-size",
        }
    }

    pub fn normalize(self, value: &str) -> String {
        let value = value.trim();
        match self {
            Self::Sans | Self::Mono => value.to_owned(),
            Self::SansSize => value
                .parse::<u32>()
                .ok()
                .map(|size| size.clamp(12, 20).to_string())
                .unwrap_or_default(),
            Self::MonoSize => value
                .parse::<f32>()
                .ok()
                .filter(|size| size.is_finite())
                .map(|size| size.clamp(10.0, 20.0).to_string())
                .unwrap_or_default(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum LayoutDivider {
    Navigator,
    History,
    HistoryFiles,
    ChangesFiles,
    ChangesEditor,
}

impl LayoutDivider {
    pub fn limits(self) -> (f32, f32, f32) {
        match self {
            Self::Navigator => (0.15, 0.178, 0.32),
            Self::History => (0.22, 0.42, 0.72),
            Self::HistoryFiles => (0.16, 0.24, 0.48),
            Self::ChangesFiles => (0.28, 0.293, 0.58),
            Self::ChangesEditor => (0.25, 0.835, 0.90),
        }
    }

    pub fn clamp(self, ratio: f32) -> f32 {
        let (min, initial, max) = self.limits();
        if ratio.is_finite() {
            ratio.clamp(min, max)
        } else {
            initial
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct LayoutRatios {
    navigator: Option<f32>,
    history: Option<f32>,
    history_files: Option<f32>,
    changes_files: Option<f32>,
    changes_editor: Option<f32>,
}

impl LayoutRatios {
    pub(crate) fn from_legacy(ratios: Vec<(String, f32)>) -> Option<Self> {
        let mut result = Self::default();
        for (name, percent) in ratios.into_iter().filter(|(_, value)| value.is_finite()) {
            let divider = match name.as_str() {
                "navigator" => LayoutDivider::Navigator,
                "history-details" => LayoutDivider::History,
                "history-files" => LayoutDivider::HistoryFiles,
                "changes-files" => LayoutDivider::ChangesFiles,
                "changes-editor" => LayoutDivider::ChangesEditor,
                _ => continue,
            };
            *result.entry(divider) = Some(divider.clamp(percent / 100.0));
        }
        (result != Self::default()).then_some(result)
    }

    pub fn load(context: &AppContext) -> Result<Self> {
        Ok(context
            .app_setting(LAYOUT_KEY)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub fn get(mut self, divider: LayoutDivider) -> f32 {
        divider.clamp(self.entry(divider).unwrap_or(divider.limits().1))
    }

    pub fn set(&mut self, divider: LayoutDivider, ratio: f32) {
        *self.entry(divider) = Some(ratio);
    }

    fn entry(&mut self, divider: LayoutDivider) -> &mut Option<f32> {
        match divider {
            LayoutDivider::Navigator => &mut self.navigator,
            LayoutDivider::History => &mut self.history,
            LayoutDivider::HistoryFiles => &mut self.history_files,
            LayoutDivider::ChangesFiles => &mut self.changes_files,
            LayoutDivider::ChangesEditor => &mut self.changes_editor,
        }
    }
}
