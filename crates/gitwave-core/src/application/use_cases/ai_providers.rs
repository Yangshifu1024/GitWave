//! Provider selection, credentials and network failover.

use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::workspace::WorkspaceSettings;
use crate::infrastructure::ai::PreparedPrompt;

#[derive(Debug, Clone, serde::Serialize)]
pub struct AiKeyStatus {
    pub provider: String,
    pub has_key: bool,
}

pub fn set_ai_api_key(workspace_id: String, provider: String, api_key: String) -> Result<()> {
    crate::infrastructure::ai::set_api_key(&workspace_id, &provider, &api_key)
}

pub fn clear_ai_api_key(workspace_id: String, provider: String) -> Result<()> {
    crate::infrastructure::ai::clear_api_key(&workspace_id, &provider)
}

pub fn get_ai_key_status(workspace_id: String, provider: String) -> Result<AiKeyStatus> {
    let has_key = crate::infrastructure::ai::has_api_key(&workspace_id, &provider)?;
    Ok(AiKeyStatus { provider, has_key })
}

pub async fn probe_ollama(base_url: Option<String>) -> Result<Vec<String>> {
    // Probes run user-supplied URLs: restrict to loopback so a compromised
    // renderer cannot turn this into an intranet scanner. The check lives at
    // the use-case entry — not in the command wrapper — so no internal or
    // future caller can bypass it with user input.
    if !ollama_probe_allowed(base_url.as_deref()) {
        return Err(AppError::protocol(
            codes::infra::UNSUPPORTED_PROVIDER,
            "ollama probe is limited to localhost",
        ));
    }
    crate::infrastructure::ai::probe_ollama(base_url).await
}

/// Whether an Ollama probe URL stays on loopback. Parsed with the real URL
/// parser — hand-rolled host extraction is bypassable (`http://evil.com#@127.0.0.1`
/// puts the "host" in the fragment while the request goes to evil.com).
pub(super) fn ollama_probe_allowed(base_url: Option<&str>) -> bool {
    let Some(raw) = base_url else {
        return true;
    };
    let trimmed = raw.trim();
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    reqwest::Url::parse(&with_scheme)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        // `host_str` keeps IPv6 brackets (`[::1]`).
        .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]")
}

// ─── AI provider chain (failover) ───────────────────────────────────────────

/// One resolved attempt in the AI provider chain: the global primary
/// first, then its configured failover entries in order.
///
/// `Debug` is hand-rolled so `api_key` never reaches logs. Deliberately
/// NOT `Serialize`: this struct must never cross the IPC boundary — only
/// `AiGenerateOutcome` (key-free) is returned to the frontend.
#[derive(Clone)]
pub struct ResolvedAiProvider {
    pub offline: bool,
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

impl std::fmt::Debug for ResolvedAiProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedAiProvider")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "***"))
            .finish()
    }
}

/// Result of a chain run — the text plus which provider produced it, so
/// the UI can tell the user when a fallback served the request.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AiGenerateOutcome {
    pub text: String,
    pub provider_used: String,
    pub used_fallback: bool,
}

/// Key lookup abstraction so chain resolution is testable without touching
/// the OS keychain; production passes `ai::get_api_key` partially applied.
pub type AiKeyLookup<'a> = dyn Fn(&str) -> Result<Option<String>> + 'a;

pub fn default_ai_model(provider: &str) -> &'static str {
    match provider {
        "anthropic" => "claude-3-5-haiku-latest",
        "ollama" => "llama3.2",
        _ => "gpt-4o-mini",
    }
}

/// Failover policy: only network-level failures (unreachable host, HTTP
/// 429/5xx, rate limits) move to the next provider. Auth failures (401/403,
/// mapped to `Credential` in `provider::http_error`) stop the chain so the
/// root cause surfaces; client errors (400/422 → `Protocol`) stop the chain
/// too — a malformed request would fail the same way elsewhere, and the
/// same-provider retry is skipped as pointless. Content and configuration
/// errors stop as well — the next provider would make the same mistake on
/// the same prompt.
pub(super) fn should_failover(err: &AppError) -> bool {
    matches!(err, AppError::Network { .. })
}

/// Resolve the primary + failover entries into concrete attempts. Cloud
/// entries whose API key cannot be resolved are skipped (they can never
/// succeed); a missing key on the *primary* is a hard error, matching the
/// pre-failover behavior. Offline mode (PM 1.6) is checked FIRST so a
/// disabled cloud primary cannot shadow a reachable Ollama fallback.
pub(super) fn resolve_ai_chain(
    settings: &WorkspaceSettings,
    key_lookup: &AiKeyLookup,
) -> Result<Vec<ResolvedAiProvider>> {
    let resolve = |provider: &str,
                   model: &Option<String>,
                   base_url: &Option<String>|
     -> Result<ResolvedAiProvider> {
        Ok(ResolvedAiProvider {
            offline: settings.ai_offline,
            provider: provider.to_string(),
            model: model
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| default_ai_model(provider).into()),
            base_url: base_url.clone(),
            api_key: if provider == "ollama" {
                None
            } else {
                key_lookup(provider)?
            },
        })
    };

    let primary = settings
        .ai_provider
        .clone()
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| {
            AppError::protocol(
                codes::usecases::AI_PROVIDER_NOT_CONFIGURED,
                "AI provider not configured in Settings",
            )
        })?;

    // Offline mode: keep only loopback Ollama entries, before cloud key checks —
    // demanding a key for a provider the user just disabled is misleading.
    if settings.ai_offline {
        let mut chain = Vec::new();
        if primary == "ollama"
            && crate::infrastructure::ai::provider::offline_ollama_base(
                settings.ai_base_url.clone(),
            )
            .is_ok()
        {
            chain.push(resolve(
                &primary,
                &settings.ai_model,
                &settings.ai_base_url,
            )?);
        }
        for fb in &settings.ai_failover {
            if fb.provider.trim() == "ollama"
                && crate::infrastructure::ai::provider::offline_ollama_base(fb.base_url.clone())
                    .is_ok()
            {
                chain.push(resolve("ollama", &fb.model, &fb.base_url)?);
            }
        }
        if chain.is_empty() {
            return Err(AppError::protocol(
                codes::usecases::AI_OFFLINE_MODE,
                "offline mode requires a loopback Ollama endpoint (configure a local endpoint or disable offline mode in AI settings)",
            ));
        }
        return Ok(chain);
    }

    let head = resolve(&primary, &settings.ai_model, &settings.ai_base_url)?;
    if head.provider != "ollama" && head.api_key.is_none() {
        return Err(AppError::credential_with(
            codes::usecases::AI_API_KEY_MISSING,
            format!("{primary} API key not configured"),
            &[("provider", primary.clone())],
        ));
    }

    let mut chain = vec![head];
    for fb in &settings.ai_failover {
        if fb.provider.trim().is_empty() {
            continue;
        }
        match resolve(&fb.provider, &fb.model, &fb.base_url) {
            Ok(entry) => {
                if entry.provider != "ollama" && entry.api_key.is_none() {
                    continue;
                }
                chain.push(entry);
            }
            // A keychain failure on an optional fallback just drops that
            // entry; the chain still serves the request if it can.
            Err(_) => continue,
        }
    }
    Ok(chain)
}

/// Run the chain in order; the first non-network outcome wins. Network
/// failures walk to the next entry; when the chain is exhausted the last
/// error is raised, with a per-provider summary when several failed.
pub(super) async fn generate_with_failover(
    chain: Vec<ResolvedAiProvider>,
    prompt: PreparedPrompt,
) -> Result<AiGenerateOutcome> {
    let total = chain.len();
    let mut failures: Vec<String> = Vec::new();
    let mut last_err: Option<AppError> = None;
    for (i, entry) in chain.into_iter().enumerate() {
        tracing::info!(
            provider = %entry.provider,
            model = %entry.model,
            attempt = i + 1,
            total,
            "ai generate"
        );
        let req = crate::infrastructure::ai::AiGenerateRequest {
            offline: entry.offline,
            provider: entry.provider.clone(),
            model: entry.model,
            base_url: entry.base_url,
            api_key: entry.api_key,
            prompt: prompt.clone(),
            // The chain loop above IS the failover — per-request fallbacks
            // stay empty (v0.3's in-request fallback field is unused here).
            fallbacks: Vec::new(),
        };
        match crate::infrastructure::ai::generate_text(req).await {
            Ok(text) => {
                return Ok(AiGenerateOutcome {
                    text,
                    provider_used: entry.provider,
                    used_fallback: i > 0,
                });
            }
            Err(e) if should_failover(&e) => {
                tracing::warn!(provider = %entry.provider, error = %e, "ai provider failed, trying next");
                failures.push(format!("{}: {e}", entry.provider));
                last_err = Some(e);
            }
            // Non-network errors (auth, config, content) stop the chain so
            // the root cause surfaces instead of being masked by later
            // providers' failures.
            Err(e) => return Err(e),
        }
    }
    let last = last_err.expect("resolve_ai_chain never returns an empty chain");
    if failures.len() > 1 {
        Err(AppError::unknown_with(
            codes::usecases::AI_ALL_PROVIDERS_FAILED,
            format!("all providers failed — {}", failures.join("; ")),
            &[("errors", failures.join("; "))],
        ))
    } else {
        Err(last)
    }
}
