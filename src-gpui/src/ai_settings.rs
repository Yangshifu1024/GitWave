//! Workspace AI provider and prompt templates. Keys and failover stay put.
use gitwave_core::domain::workspace::WorkspaceSettings;

pub(crate) fn provider_choice(stored: Option<&str>) -> Option<&'static str> {
    match stored.unwrap_or("").trim() {
        "openai" => Some("openai"),
        "anthropic" => Some("anthropic"),
        "ollama" => Some("ollama"),
        _ => None,
    }
}

pub(crate) fn apply_provider(
    settings: &mut WorkspaceSettings,
    choice: Option<&str>,
    model: &str,
    offline: bool,
) {
    settings.ai_provider = provider_choice(choice).map(str::to_owned);
    let model = model.trim();
    settings.ai_model = if settings.ai_provider.is_none() || model.is_empty() {
        None
    } else {
        Some(model.to_owned())
    };
    settings.ai_offline = offline;
}

pub(crate) fn template_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

pub(crate) fn apply_templates(settings: &mut WorkspaceSettings, templates: [&str; 5]) {
    let [commit, conflict, pr, reflog, health] = templates;
    settings.prompt_templates.commit = template_value(commit);
    settings.prompt_templates.conflict = template_value(conflict);
    settings.prompt_templates.pr = template_value(pr);
    settings.prompt_templates.reflog = template_value(reflog);
    settings.prompt_templates.health = template_value(health);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitwave_core::domain::workspace::PromptTemplates;

    fn stored() -> WorkspaceSettings {
        WorkspaceSettings {
            ai_base_url: Some("https://example.test".into()),
            prompt_templates: PromptTemplates {
                commit: Some("keep".into()),
                ..PromptTemplates::default()
            },
            ..WorkspaceSettings::default()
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
    fn saving_a_provider_keeps_the_templates_and_base_url() {
        let mut settings = stored();
        apply_provider(&mut settings, Some("ollama"), " llama3.2 ", true);
        assert_eq!(settings.ai_provider.as_deref(), Some("ollama"));
        assert_eq!(settings.ai_model.as_deref(), Some("llama3.2"));
        assert!(settings.ai_offline);
        assert_eq!(
            settings.ai_base_url.as_deref(),
            Some("https://example.test")
        );
        assert_eq!(settings.prompt_templates.commit.as_deref(), Some("keep"));
    }

    #[test]
    fn clearing_the_provider_drops_the_model_and_keeps_the_rest() {
        let mut settings = stored();
        apply_provider(&mut settings, Some("openai"), "gpt-4o-mini", false);
        apply_provider(&mut settings, None, "gpt-4o-mini", false);
        assert!(settings.ai_provider.is_none());
        assert!(settings.ai_model.is_none());
        assert!(!settings.ai_offline);
        assert_eq!(settings.prompt_templates.commit.as_deref(), Some("keep"));
    }

    #[test]
    fn blank_templates_clear_and_text_is_trimmed() {
        let mut settings = stored();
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
}
