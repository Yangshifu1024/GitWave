package app

import (
	"context"
	"encoding/json"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
)

// GlobalAISettingsKey is the app_settings key for app-wide AI provider configuration.
const GlobalAISettingsKey = "gitwave.ai.providers"

// GlobalAISettings holds app-wide AI provider configuration persisted in app_settings.
type GlobalAISettings struct {
	Provider      *string                   `json:"provider"`
	Model         *string                   `json:"model"`
	BaseURL       *string                   `json:"base_url"`
	Offline       bool                      `json:"offline"`
	Failover      []domain.AIProviderConfig `json:"failover"`
	ReplyLanguage *string                   `json:"reply_language,omitempty"`
}

// LoadedGlobalAISettings pairs decoded GlobalAISettings with the raw JSON snapshot for CAS.
type LoadedGlobalAISettings struct {
	Settings GlobalAISettings
	Snapshot *string
}

// GetGlobalAISettings reads the app-wide AI configuration and its CAS snapshot.
func (a *AppContext) GetGlobalAISettings(ctx context.Context) (LoadedGlobalAISettings, error) {
	if a.Settings == nil {
		return LoadedGlobalAISettings{
			Settings: GlobalAISettings{Failover: []domain.AIProviderConfig{}},
		}, nil
	}
	raw, ok, err := a.Settings.Get(ctx, GlobalAISettingsKey)
	if err != nil {
		return LoadedGlobalAISettings{}, err
	}
	if !ok {
		return LoadedGlobalAISettings{
			Settings: GlobalAISettings{Failover: []domain.AIProviderConfig{}},
			Snapshot: nil,
		}, nil
	}
	var cfg GlobalAISettings
	if err := json.Unmarshal([]byte(raw), &cfg); err != nil {
		return LoadedGlobalAISettings{}, domain.NewUnknownError(errcodes.PersistSerdeError, err.Error()).WithCause(err)
	}
	if cfg.Failover == nil {
		cfg.Failover = []domain.AIProviderConfig{}
	}
	snap := raw
	return LoadedGlobalAISettings{Settings: cfg, Snapshot: &snap}, nil
}

// SaveGlobalAISettings persists next using CompareAndSet, returning UsecaseAISettingsChanged on conflict.
func (a *AppContext) SaveGlobalAISettings(ctx context.Context, expectedSnapshot *string, next GlobalAISettings) (string, error) {
	if next.Provider != nil && *next.Provider != "" && !ai.IsSupportedProvider(*next.Provider) {
		return "", domain.NewProtocolError(errcodes.UsecaseAIProviderUnsupported, "unsupported AI provider")
	}
	for _, fb := range next.Failover {
		if !ai.IsSupportedProvider(fb.Provider) {
			return "", domain.NewProtocolError(errcodes.UsecaseAIFailoverProviderUnsupported, "unsupported AI failover provider")
		}
	}
	if next.Failover == nil {
		next.Failover = []domain.AIProviderConfig{}
	}
	rawBytes, err := json.Marshal(next)
	if err != nil {
		return "", domain.NewUnknownError(errcodes.PersistSerdeError, err.Error()).WithCause(err)
	}
	raw := string(rawBytes)
	updated, err := a.Settings.CompareAndSet(ctx, GlobalAISettingsKey, expectedSnapshot, raw)
	if err != nil {
		return "", err
	}
	if !updated {
		return "", domain.NewVersionConflictError(
			errcodes.UsecaseAISettingsChanged,
			"AI settings were modified by another window or instance",
		)
	}
	return raw, nil
}
