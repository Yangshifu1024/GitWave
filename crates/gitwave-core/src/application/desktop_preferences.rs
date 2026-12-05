//! Application access to stored desktop preferences.

pub use gitwave_domain::desktop_preferences::*;

use super::AppContext;
use crate::domain::error::Result;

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

pub fn load_layout_ratios(context: &AppContext) -> Result<LayoutRatios> {
    Ok(context
        .app_setting(LAYOUT_KEY)?
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}
