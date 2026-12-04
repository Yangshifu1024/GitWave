//! Application-wide AI providers and workspace prompt preferences.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::AppContext;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::workspace::{AiProviderConfig, Workspace, WorkspaceSettings};
use crate::infrastructure::ai;
use crate::infrastructure::persistence::{AppSettingsRepository, SqliteAppSettingsRepo};

const SETTINGS_KEY: &str = "gitwave.ai.providers";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(default)]
pub struct GlobalAiSettings {
    pub ai_provider: Option<String>,
    pub ai_model: Option<String>,
    pub ai_base_url: Option<String>,
    pub ai_failover: Vec<AiProviderConfig>,
    pub migration_source: Option<String>,
    key_sources: BTreeMap<String, KeySource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
enum KeySource {
    LegacyWorkspace(String),
    GlobalVersion(String),
}

impl KeySource {
    fn new_global() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self::GlobalVersion(format!("{:x}-{now:x}-{sequence:x}", std::process::id()))
    }

    fn scope(&self, ctx: &AppContext) -> String {
        match self {
            Self::LegacyWorkspace(id) => id.clone(),
            Self::GlobalVersion(version) => format!("{}-{version}", ctx.ai_key_scope),
        }
    }

    fn retire(self, ctx: &AppContext, provider: &str) -> Result<()> {
        if matches!(self, Self::GlobalVersion(_)) {
            ai::clear_api_key(&self.scope(ctx), provider)?;
        }
        Ok(())
    }
}

impl GlobalAiSettings {
    pub(crate) fn apply_to(&self, workspace: &mut WorkspaceSettings) {
        workspace.ai_provider.clone_from(&self.ai_provider);
        workspace.ai_model.clone_from(&self.ai_model);
        workspace.ai_base_url.clone_from(&self.ai_base_url);
        workspace.ai_failover.clone_from(&self.ai_failover);
    }

    pub(crate) fn key(&self, ctx: &AppContext, provider: &str) -> Result<Option<String>> {
        match self.key_sources.get(provider) {
            Some(source) => ai::get_api_key(&source.scope(ctx), provider),
            None => Ok(None),
        }
    }

    pub fn has_key(&self, ctx: &AppContext, provider: &str) -> Result<bool> {
        Ok(self.key(ctx, provider)?.is_some())
    }
}

fn legacy_settings(workspaces: &[Workspace], preferred: Option<&str>) -> GlobalAiSettings {
    let configured = workspaces
        .iter()
        .filter(|workspace| provider_choice(workspace.settings.ai_provider.as_deref()).is_some());
    let Some(source) = configured.max_by_key(|workspace| {
        (
            preferred == Some(workspace.id.as_str()),
            workspace.updated_at,
            &workspace.id,
        )
    }) else {
        return GlobalAiSettings::default();
    };
    let settings = &source.settings;
    let ai_provider = provider_choice(settings.ai_provider.as_deref()).map(str::to_owned);
    let ai_failover: Vec<_> = settings
        .ai_failover
        .iter()
        .filter_map(|item| {
            let provider = provider_choice(Some(&item.provider))?;
            Some(AiProviderConfig {
                provider: provider.to_owned(),
                ..item.clone()
            })
        })
        .collect();
    let key_sources = ai_provider
        .iter()
        .chain(ai_failover.iter().map(|item| &item.provider))
        .filter_map(|provider| key_provider(Some(provider)))
        .map(|provider| {
            (
                provider.to_owned(),
                KeySource::LegacyWorkspace(source.id.clone()),
            )
        })
        .collect();
    GlobalAiSettings {
        ai_provider,
        ai_model: settings.ai_model.clone(),
        ai_base_url: settings.ai_base_url.clone(),
        ai_failover,
        migration_source: Some(source.name.clone()),
        key_sources,
    }
}

fn read_settings(storage: &SqliteAppSettingsRepo) -> Result<GlobalAiSettings> {
    decode_settings(storage.get(SETTINGS_KEY)?.as_deref())
}

fn decode_settings(value: Option<&str>) -> Result<GlobalAiSettings> {
    value
        .map(|value| serde_json::from_str(value).map_err(settings_error))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn settings_error(error: serde_json::Error) -> AppError {
    AppError::unknown_with(
        codes::infra::SQLITE_ERROR,
        format!("AI provider settings: {error}"),
        &[("error", error.to_string())],
    )
}

pub fn seed_global_settings(
    ctx: &AppContext,
    workspaces: &[Workspace],
    preferred: Option<&str>,
) -> Result<()> {
    let storage = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if storage.get(SETTINGS_KEY)?.is_none() {
        let settings = legacy_settings(workspaces, preferred);
        storage.set_default(
            SETTINGS_KEY,
            &serde_json::to_string(&settings).map_err(settings_error)?,
        )?;
    }
    Ok(())
}

pub fn get_global_settings(ctx: &AppContext) -> Result<GlobalAiSettings> {
    let storage = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    read_settings(&storage)
}

pub fn save_global_settings(
    ctx: &AppContext,
    loaded: &GlobalAiSettings,
    mut settings: GlobalAiSettings,
    key: Option<(&str, &str)>,
) -> Result<GlobalAiSettings> {
    if let Some(provider) = &settings.ai_provider
        && provider_choice(Some(provider)) != Some(provider.as_str())
    {
        return Err(AppError::protocol_with(
            codes::usecases::AI_PROVIDER_UNSUPPORTED,
            format!("unsupported AI provider: {provider}"),
            &[("provider", provider.clone())],
        ));
    }
    if let Some(entry) = settings
        .ai_failover
        .iter()
        .find(|entry| provider_choice(Some(&entry.provider)) != Some(entry.provider.as_str()))
    {
        return Err(AppError::protocol_with(
            codes::usecases::AI_FAILOVER_PROVIDER_UNSUPPORTED,
            format!("unsupported AI fallback provider: {}", entry.provider),
            &[("provider", entry.provider.clone())],
        ));
    }
    let storage = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let expected = check_snapshot(&storage, loaded)?;
    settings.key_sources.clone_from(&loaded.key_sources);
    settings.migration_source = None;
    let Some((provider, key)) = key else {
        write_settings(&storage, expected.as_deref(), &settings)?;
        return Ok(settings);
    };
    if key_provider(Some(provider)) != Some(provider) {
        return Err(AppError::protocol(
            codes::usecases::AI_PROVIDER_UNSUPPORTED,
            "this AI provider does not accept a key",
        ));
    }
    // Publish the destination and key reference together. A failed write must
    // leave the old destination using only its original credential.
    let source = KeySource::new_global();
    let retired = settings
        .key_sources
        .insert(provider.to_owned(), source.clone());
    ai::set_api_key(&source.scope(ctx), provider, key)?;
    if let Err(error) = write_settings(&storage, expected.as_deref(), &settings) {
        if let Err(cleanup) = source.retire(ctx, provider) {
            tracing::warn!(%cleanup, "remove unpublished AI key");
        }
        return Err(error);
    }
    if let Some(retired) = retired
        && let Err(error) = retired.retire(ctx, provider)
    {
        tracing::warn!(%error, "remove replaced AI key");
    }
    Ok(settings)
}

pub fn clear_global_key(
    ctx: &AppContext,
    loaded: &GlobalAiSettings,
    provider: &str,
) -> Result<(GlobalAiSettings, Option<AppError>)> {
    let storage = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let expected = check_snapshot(&storage, loaded)?;
    let mut settings = loaded.clone();
    let cleanup = if let Some(source) = settings.key_sources.remove(provider) {
        write_settings(&storage, expected.as_deref(), &settings)?;
        source.retire(ctx, provider).err()
    } else {
        None
    };
    Ok((settings, cleanup))
}

fn check_snapshot(
    storage: &SqliteAppSettingsRepo,
    loaded: &GlobalAiSettings,
) -> Result<Option<String>> {
    let snapshot = storage.get(SETTINGS_KEY)?;
    if decode_settings(snapshot.as_deref())? == *loaded {
        Ok(snapshot)
    } else {
        Err(settings_changed())
    }
}

fn write_settings(
    storage: &SqliteAppSettingsRepo,
    expected: Option<&str>,
    settings: &GlobalAiSettings,
) -> Result<()> {
    let json = serde_json::to_string(settings).map_err(settings_error)?;
    if storage.compare_and_set(SETTINGS_KEY, expected, &json)? {
        Ok(())
    } else {
        Err(settings_changed())
    }
}

fn settings_changed() -> AppError {
    AppError::version_conflict(
        codes::usecases::AI_SETTINGS_CHANGED,
        "AI provider settings changed in another window. Reopen Settings and try again.",
    )
}

pub fn provider_choice(stored: Option<&str>) -> Option<&'static str> {
    match stored.unwrap_or("").trim() {
        "openai" => Some("openai"),
        "anthropic" => Some("anthropic"),
        "ollama" => Some("ollama"),
        _ => None,
    }
}

pub fn apply_provider(settings: &mut GlobalAiSettings, choice: Option<&str>, model: &str) {
    settings.ai_provider = provider_choice(choice).map(str::to_owned);
    let model = model.trim();
    settings.ai_model = if settings.ai_provider.is_none() || model.is_empty() {
        None
    } else {
        Some(model.to_owned())
    };
}

pub fn template_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

pub fn apply_templates(settings: &mut WorkspaceSettings, templates: [&str; 5]) {
    let [commit, conflict, pr, reflog, health] = templates;
    settings.prompt_templates.commit = template_value(commit);
    settings.prompt_templates.conflict = template_value(conflict);
    settings.prompt_templates.pr = template_value(pr);
    settings.prompt_templates.reflog = template_value(reflog);
    settings.prompt_templates.health = template_value(health);
}

pub fn save_workspace_preferences(
    ctx: &AppContext,
    workspace_id: &str,
    offline: bool,
    templates: [&str; 5],
) -> Result<()> {
    use crate::infrastructure::persistence::WorkspaceRepository;

    let repository = ctx
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut settings = repository
        .get(workspace_id)?
        .ok_or_else(|| {
            AppError::protocol_with(
                codes::usecases::WORKSPACE_NOT_FOUND,
                format!("workspace not found: {workspace_id}"),
                &[("id", workspace_id.to_owned())],
            )
        })?
        .settings;
    settings.ai_offline = offline;
    apply_templates(&mut settings, templates);
    repository.update_settings(workspace_id, &settings)
}

pub fn key_provider(choice: Option<&str>) -> Option<&'static str> {
    match provider_choice(choice) {
        Some(provider) if provider != "ollama" => Some(provider),
        _ => None,
    }
}

pub fn key_to_store(choice: Option<&str>, raw: &str) -> Option<(&'static str, String)> {
    let provider = key_provider(choice)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some((provider, trimmed.to_owned()))
    }
}

pub fn apply_base_url(settings: &mut GlobalAiSettings, raw: &str) {
    settings.ai_base_url = template_value(raw);
}

pub fn apply_failover(settings: &mut GlobalAiSettings, rows: &[(&str, &str, Option<&str>)]) {
    settings.ai_failover = rows
        .iter()
        .filter_map(|(provider, model, base_url)| {
            let provider = provider_choice(Some(provider))?;
            Some(AiProviderConfig {
                provider: provider.to_owned(),
                model: template_value(model),
                base_url: base_url.and_then(template_value),
            })
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_settings_cannot_reattach_a_cleared_legacy_key() {
        let storage = SqliteAppSettingsRepo::open_in_memory().unwrap();
        let mut migrated = GlobalAiSettings::default();
        migrated
            .key_sources
            .insert("openai".into(), KeySource::LegacyWorkspace("legacy".into()));
        write_settings(&storage, None, &migrated).unwrap();
        let snapshot = storage.get(SETTINGS_KEY).unwrap();
        write_settings(&storage, snapshot.as_deref(), &GlobalAiSettings::default()).unwrap();
        let stale_write = write_settings(&storage, snapshot.as_deref(), &migrated).unwrap_err();
        assert_eq!(stale_write.code(), codes::usecases::AI_SETTINGS_CHANGED);
        assert!(read_settings(&storage).unwrap().key_sources.is_empty());
    }

    #[test]
    fn migration_keeps_one_complete_configuration_and_never_replaces_it() {
        let ctx = crate::application::use_cases::tests::fresh_ctx();
        let mut first = super::super::create_workspace(&ctx, "Previous workspace".into()).unwrap();
        first.settings.ai_provider = Some("openai".into());
        first.settings.ai_model = Some("preferred-model".into());
        first.settings.ai_base_url = Some("https://preferred.example.test".into());
        first.settings.ai_failover = vec![AiProviderConfig {
            provider: "anthropic".into(),
            ..Default::default()
        }];

        let mut second = super::super::create_workspace(&ctx, "Newer workspace".into()).unwrap();
        second.settings.ai_provider = Some("anthropic".into());
        second.settings.ai_base_url = Some("https://unrelated.example.test".into());
        second.updated_at = first.updated_at + 1;

        let workspaces = [first.clone(), second.clone()];
        let fallback = legacy_settings(&workspaces, None);
        assert_eq!(fallback.ai_provider.as_deref(), Some("anthropic"));
        assert_eq!(
            fallback.key_sources.get("anthropic"),
            Some(&KeySource::LegacyWorkspace(second.id.clone()))
        );
        seed_global_settings(&ctx, &workspaces, Some(&first.id)).unwrap();
        let imported = get_global_settings(&ctx).unwrap();
        assert_eq!(imported.ai_provider, first.settings.ai_provider);
        assert_eq!(imported.ai_model, first.settings.ai_model);
        assert_eq!(imported.ai_base_url, first.settings.ai_base_url);
        assert_eq!(imported.ai_failover, first.settings.ai_failover);
        assert_eq!(
            imported.key_sources.get("openai"),
            Some(&KeySource::LegacyWorkspace(first.id.clone()))
        );
        assert_eq!(
            imported.key_sources.get("anthropic"),
            Some(&KeySource::LegacyWorkspace(first.id.clone()))
        );

        let cleared =
            save_global_settings(&ctx, &imported, GlobalAiSettings::default(), None).unwrap();
        seed_global_settings(&ctx, &workspaces, Some(&second.id)).unwrap();
        assert_eq!(get_global_settings(&ctx).unwrap(), cleared);
        assert!(cleared.ai_provider.is_none());
    }

    fn stored() -> GlobalAiSettings {
        GlobalAiSettings {
            ai_base_url: Some("https://example.test".into()),
            ..GlobalAiSettings::default()
        }
    }

    #[test]
    fn an_unknown_provider_is_not_configured() {
        assert_eq!(provider_choice(None), None);
        assert_eq!(provider_choice(Some(" ")), None);
        assert_eq!(provider_choice(Some("azure")), None);
        assert_eq!(provider_choice(Some(" ollama ")), Some("ollama"));
    }

    #[test]
    fn saving_a_provider_keeps_the_base_url() {
        let mut settings = stored();
        apply_provider(&mut settings, Some("ollama"), " llama3.2 ");
        assert_eq!(settings.ai_provider.as_deref(), Some("ollama"));
        assert_eq!(settings.ai_model.as_deref(), Some("llama3.2"));
        assert_eq!(
            settings.ai_base_url.as_deref(),
            Some("https://example.test")
        );
    }

    #[test]
    fn clearing_the_provider_drops_the_model_and_keeps_the_rest() {
        let mut settings = stored();
        apply_provider(&mut settings, Some("openai"), "gpt-4o-mini");
        apply_provider(&mut settings, None, "gpt-4o-mini");
        assert!(settings.ai_provider.is_none());
        assert!(settings.ai_model.is_none());
    }

    #[test]
    fn blank_templates_clear_and_text_is_trimmed() {
        let mut settings = WorkspaceSettings::default();
        apply_templates(
            &mut settings,
            ["  keep the subject  ", " ", "", "reflog", "health"],
        );
        assert_eq!(
            settings.prompt_templates.commit.as_deref(),
            Some("keep the subject")
        );
        assert!(settings.prompt_templates.conflict.is_none());
        assert!(settings.prompt_templates.pr.is_none());
        assert_eq!(settings.prompt_templates.reflog.as_deref(), Some("reflog"));
        assert_eq!(settings.prompt_templates.health.as_deref(), Some("health"));
        assert_eq!(settings.ai_provider.as_deref(), None);
        apply_templates(&mut settings, [""; 5]);
        assert!(settings.prompt_templates.commit.is_none());
        assert!(settings.prompt_templates.reflog.is_none());
    }

    #[test]
    fn failover_rows_keep_order_and_drop_unknown_providers() {
        let mut settings = stored();
        settings.ai_provider = Some("openai".into());
        apply_failover(
            &mut settings,
            &[
                (" ollama ", " llama3.2 ", Some(" ")),
                ("azure", "x", None),
                ("anthropic", "", Some(" https://anthropic.test ")),
            ],
        );
        assert_eq!(settings.ai_provider.as_deref(), Some("openai"));
        assert_eq!(settings.ai_failover.len(), 2);
        assert_eq!(settings.ai_failover[0].provider, "ollama");
        assert_eq!(settings.ai_failover[0].model.as_deref(), Some("llama3.2"));
        assert!(settings.ai_failover[0].base_url.is_none());
        assert_eq!(settings.ai_failover[1].provider, "anthropic");
        assert!(settings.ai_failover[1].model.is_none());
        assert_eq!(
            settings.ai_failover[1].base_url.as_deref(),
            Some("https://anthropic.test")
        );
        apply_failover(&mut settings, &[]);
        assert!(settings.ai_failover.is_empty());
        assert_eq!(settings.ai_provider.as_deref(), Some("openai"));
    }

    #[test]
    fn a_blank_or_local_key_is_not_stored() {
        assert_eq!(key_to_store(None, "secret"), None);
        assert_eq!(key_to_store(Some("ollama"), "secret"), None);
        assert_eq!(key_to_store(Some("azure"), "secret"), None);
        assert_eq!(key_to_store(Some("openai"), "  "), None);
        assert_eq!(
            key_to_store(Some(" anthropic "), "  secret  "),
            Some(("anthropic", "secret".to_owned()))
        );
    }

    #[test]
    fn a_blank_base_url_clears_and_text_is_trimmed() {
        let mut settings = stored();
        settings.ai_provider = Some("ollama".into());
        apply_base_url(&mut settings, "  http://127.0.0.1:11435  ");
        assert_eq!(
            settings.ai_base_url.as_deref(),
            Some("http://127.0.0.1:11435")
        );
        assert_eq!(settings.ai_provider.as_deref(), Some("ollama"));
        apply_base_url(&mut settings, " ");
        assert!(settings.ai_base_url.is_none());
        assert_eq!(settings.ai_provider.as_deref(), Some("ollama"));
    }
}
