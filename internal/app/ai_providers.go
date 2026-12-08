package app

import (
	"context"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
)

// SetProviderAPIKey stores an API key in the OS keychain without returning it to the UI.
func (a *AppContext) SetProviderAPIKey(provider, key string) error {
	if !ai.IsSupportedProvider(provider) {
		return domain.NewProtocolError(errcodes.UsecaseAIProviderUnsupported, "unsupported AI provider")
	}
	return ai.SetAPIKey(a.Secrets, provider, key)
}

// DeleteProviderAPIKey deletes a provider's API key from the OS keychain.
func (a *AppContext) DeleteProviderAPIKey(provider string) error {
	return ai.DeleteAPIKey(a.Secrets, provider)
}

// GetProviderKeyStatuses returns whether each provider has a configured API key (never plaintext).
func (a *AppContext) GetProviderKeyStatuses() (map[string]bool, error) {
	statuses := make(map[string]bool, 3)
	for _, p := range []string{"openai", "anthropic", "ollama"} {
		has, err := ai.HasAPIKey(a.Secrets, p)
		if err != nil {
			return nil, err
		}
		statuses[p] = has
	}
	return statuses, nil
}

// ProbeOllamaModels queries an Ollama server's `/api/tags` endpoint to list locally available models.
func (a *AppContext) ProbeOllamaModels(ctx context.Context, baseURL string, offline bool) ([]string, error) {
	return a.AI.ProbeOllamaModels(ctx, baseURL, offline)
}

func (a *AppContext) resolveProviderChain(ctx context.Context, workspaceID, repoID string) ([]ai.ProviderConfig, bool, *string, error) {
	ws, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, false, nil, err
	}
	eff := effectiveWorkspaceSettings(ws, repo)
	globalLoaded, err := a.GetGlobalAISettings(ctx)
	if err != nil {
		return nil, false, nil, err
	}
	g := globalLoaded.Settings

	offline := g.Offline || eff.AIOffline
	primaryProvider := derefStr(eff.AIProvider)
	if primaryProvider == "" {
		primaryProvider = derefStr(g.Provider)
	}
	if primaryProvider == "" {
		return nil, offline, nil, domain.NewProtocolError(
			errcodes.UsecaseAIProviderNotConfigured,
			"no AI provider configured",
		)
	}

	primaryModel := derefStr(eff.AIModel)
	if primaryModel == "" {
		primaryModel = derefStr(g.Model)
	}
	primaryBase := derefStr(eff.AIBaseURL)
	if primaryBase == "" {
		primaryBase = derefStr(g.BaseURL)
	}

	rawChain := []domain.AIProviderConfig{{
		Provider: primaryProvider,
		Model:    strPtrIfNonEmpty(primaryModel),
		BaseURL:  strPtrIfNonEmpty(primaryBase),
	}}
	if len(eff.AIFailover) > 0 {
		rawChain = append(rawChain, eff.AIFailover...)
	} else if len(g.Failover) > 0 {
		rawChain = append(rawChain, g.Failover...)
	}

	chain := make([]ai.ProviderConfig, 0, len(rawChain))
	for _, entry := range rawChain {
		pName := strings.ToLower(strings.TrimSpace(entry.Provider))
		if pName == "" {
			continue
		}
		apiKey := ""
		if pName != "ollama" {
			k, _, kErr := ai.GetAPIKey(a.Secrets, pName)
			if kErr != nil {
				return nil, offline, nil, kErr
			}
			apiKey = k
		}
		chain = append(chain, ai.ProviderConfig{
			Provider: pName,
			Model:    derefStr(entry.Model),
			BaseURL:  derefStr(entry.BaseURL),
			APIKey:   apiKey,
		})
	}

	replyLang := g.ReplyLanguage
	if replyLang == nil && a.Settings != nil {
		if raw, ok, _ := a.Settings.Get(ctx, domain.ReplyLanguageKey); ok {
			trimmed := strings.Trim(raw, `"`)
			if sanitized, valid := domain.SanitizeAILanguage(&trimmed); valid {
				replyLang = &sanitized
			}
		}
	}
	return chain, offline, replyLang, nil
}

func derefStr(p *string) string {
	if p == nil {
		return ""
	}
	return strings.TrimSpace(*p)
}

func strPtrIfNonEmpty(s string) *string {
	if s == "" {
		return nil
	}
	v := s
	return &v
}
