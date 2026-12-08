package app

import (
	"context"
	"encoding/json"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/infra/proxy"
	"github.com/Yangshifu1024/GitWave/internal/infra/ssh"
)

const proxySettingsKey = "proxy"

// LoadProxySettings reads persisted proxy settings and updates Proxy.Manager.
func (a *AppContext) LoadProxySettings(ctx context.Context) (domain.ProxySettings, error) {
	settings := domain.DefaultProxySettings()
	if a.Settings == nil {
		_ = a.Proxy.Apply(settings)
		return settings, nil
	}
	raw, ok, err := a.Settings.Get(ctx, proxySettingsKey)
	if err != nil {
		return settings, err
	}
	if ok {
		if uErr := json.Unmarshal([]byte(raw), &settings); uErr != nil {
			return domain.DefaultProxySettings(), domain.NewUnknownError(errcodes.PersistSerdeError, uErr.Error()).WithCause(uErr)
		}
	}
	if err := a.Proxy.Apply(settings); err != nil {
		return settings, err
	}
	return settings, nil
}

// SaveProxySettings validates, applies immediately to HTTP/Git proxy snapshots, and persists settings.
func (a *AppContext) SaveProxySettings(ctx context.Context, settings domain.ProxySettings) error {
	if err := a.Proxy.Apply(settings); err != nil {
		return err
	}
	if a.Settings == nil {
		return nil
	}
	raw, err := json.Marshal(settings)
	if err != nil {
		return domain.NewUnknownError(errcodes.UsecaseProxySerializeFailed, err.Error()).WithCause(err)
	}
	return a.Settings.Set(ctx, proxySettingsKey, string(raw))
}

func (a *AppContext) ListSSHKeys(ctx context.Context) ([]ssh.SSHKeyInfo, error) {
	return a.SSH.ListKeys(ctx)
}

func (a *AppContext) ListSSHKeysWithStatus(ctx context.Context) (ssh.KeyListStatus, error) {
	return a.SSH.ListKeysWithStatus(ctx)
}

func (a *AppContext) AddSSHKey(ctx context.Context, path string) error {
	return a.SSH.AddKey(ctx, path)
}

func (a *AppContext) RemoveSSHKey(ctx context.Context, path string) error {
	return a.SSH.RemoveKey(ctx, path)
}

func (a *AppContext) TestSSHConnection(ctx context.Context, host, user string) (string, bool, error) {
	return a.SSH.TestConnection(ctx, host, user)
}

// StartWindowsAgentService attempts to start the OpenSSH Authentication Agent service on Windows.
func (a *AppContext) StartWindowsAgentService(ctx context.Context) error {
	return a.SSH.StartWindowsAgentService(ctx)
}

// DetectedSystemProxy returns a credential-masked description of the detected OS/environment proxy, or "".
func (a *AppContext) DetectedSystemProxy() string {
	snap := proxy.DetectSystemProxy()
	if snap.Clear {
		return ""
	}
	if snap.HTTPSProxy != "" {
		return proxy.MaskProxyURL(snap.HTTPSProxy)
	}
	if snap.HTTPProxy != "" {
		return proxy.MaskProxyURL(snap.HTTPProxy)
	}
	return ""
}
