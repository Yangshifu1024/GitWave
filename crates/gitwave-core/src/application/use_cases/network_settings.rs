//! Application proxy preferences and SSH agent actions.

use super::AppContext;
use crate::domain::app_settings::{ProxyMode, ProxySettings};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::infrastructure::proxy::{
    apply_settings as infra_apply_proxy_settings, normalize_manual_url as infra_normalize_proxy_url,
};
use crate::infrastructure::ssh::keys::{expand_tilde, SshKeyList, SshTestResult};
use gitwave_storage::AppSettingsRepository;

/// The `app_settings` key holding the proxy configuration (F013).
const PROXY_SETTINGS_KEY: &str = "proxy";

/// Read the proxy settings; unset / corrupt store entries fall back to the
/// default (follow the system proxy, no manual URL).
pub fn get_proxy_settings(ctx: &AppContext) -> Result<ProxySettings> {
    let raw = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(PROXY_SETTINGS_KEY)?;
    let Some(raw) = raw else {
        return Ok(ProxySettings::default());
    };
    match serde_json::from_str(&raw) {
        Ok(settings) => Ok(settings),
        Err(e) => {
            tracing::warn!("stored proxy settings unreadable, using defaults: {e}");
            Ok(ProxySettings::default())
        }
    }
}

/// Persist the new settings and publish a snapshot for subsequent operations.
pub fn set_proxy_settings(ctx: &AppContext, settings: ProxySettings) -> Result<ProxySettings> {
    let store = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let settings = validate_and_store_proxy_settings(&*store, settings)?;
    infra_apply_proxy_settings(&settings);
    Ok(settings)
}

/// Tests can validate and persist settings without changing the current proxy.
pub(super) fn validate_and_store_proxy_settings(
    store: &dyn AppSettingsRepository,
    mut settings: ProxySettings,
) -> Result<ProxySettings> {
    if matches!(settings.mode, ProxyMode::Manual) {
        let url = settings.manual_url.as_deref().unwrap_or("").trim();
        if url.is_empty() {
            // Manual mode before an address is typed simply means no proxy.
            settings.manual_url = None;
        } else {
            let Some(normalized) = infra_normalize_proxy_url(url) else {
                return Err(AppError::protocol_with(
                    codes::usecases::PROXY_URL_INVALID,
                    format!("invalid manual proxy url: {url:?}"),
                    &[("url", url.to_string())],
                ));
            };
            settings.manual_url = Some(normalized);
        }
    } else if settings.manual_url.as_deref().map(str::trim) == Some("") {
        // A blank URL in system/off mode means "none", not "empty string".
        settings.manual_url = None;
    }

    let json = serde_json::to_string(&settings).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::PROXY_SERIALIZE_FAILED,
            format!("serialize proxy settings: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    store.set(PROXY_SETTINGS_KEY, &json)?;
    Ok(settings)
}

pub fn list_ssh_keys() -> Result<SshKeyList> {
    crate::infrastructure::ssh::keys::list_loaded()
}

pub fn add_ssh_key(path: String) -> Result<()> {
    let p = expand_tilde(&path);
    crate::infrastructure::ssh::keys::add(&p)
}

pub fn delete_ssh_key(path: String) -> Result<()> {
    let p = expand_tilde(&path);
    crate::infrastructure::ssh::keys::delete(&p)
}

pub fn test_ssh_connection(host: String, user: String) -> Result<SshTestResult> {
    crate::infrastructure::ssh::keys::test_connection(&host, &user)
}

/// Ask the OS to start the ssh-agent service (Windows only — via one UAC
/// prompt). On other platforms the UI guides the user to a terminal.
pub fn start_ssh_agent_service() -> Result<()> {
    #[cfg(windows)]
    {
        crate::infrastructure::ssh::keys::start_windows_agent_service()
    }
    #[cfg(not(windows))]
    {
        Err(AppError::protocol(
            codes::infra::AGENT_START_FAILED,
            "starting the ssh-agent service is only supported on Windows; \
             on macOS/Linux run eval $(ssh-agent)",
        ))
    }
}
