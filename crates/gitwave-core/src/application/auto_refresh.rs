use serde_json::{json, Value};

use crate::{
    application::AppContext, domain::error::Result,
    infrastructure::persistence::AppSettingsRepository,
};

pub const KEY: &str = "auto_refresh";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preference {
    pub enabled: bool,
    pub minutes: u32,
}

impl Default for Preference {
    fn default() -> Self {
        Self {
            enabled: false,
            minutes: 5,
        }
    }
}

pub fn minutes(raw: &str) -> u32 {
    raw.trim_matches(|ch: char| ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}'))
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .map_or(Preference::default().minutes, |number| {
            number.round().clamp(1., 1440.) as u32
        })
}

pub fn load(context: &AppContext) -> Result<Preference> {
    let stored = context
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(KEY)?;
    let value = stored
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_default();
    let interval = &value["interval_minutes"];
    Ok(Preference {
        enabled: value["enabled"].as_bool().unwrap_or(false),
        minutes: interval
            .as_str()
            .map(minutes)
            .or_else(|| interval.as_f64().map(|n| minutes(&n.to_string())))
            .unwrap_or(Preference::default().minutes),
    })
}

pub fn save(context: &AppContext, preference: Preference) -> Result<()> {
    let value = json!({"enabled": preference.enabled, "interval_minutes": preference.minutes});
    context
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set(KEY, &value.to_string())
}
