package domain

import "encoding/json"

// ProxyMode selects which proxy source GitWave uses for outbound network paths.
type ProxyMode string

const (
	ProxyModeSystem ProxyMode = "system"
	ProxyModeManual ProxyMode = "manual"
	ProxyModeOff    ProxyMode = "off"
)

// ProxySettings is the persisted `proxy` entry in app_settings.
type ProxySettings struct {
	Mode      ProxyMode `json:"mode"`
	ManualURL *string   `json:"manual_url"`
}

// DefaultProxySettings returns the default system proxy configuration.
func DefaultProxySettings() ProxySettings {
	return ProxySettings{Mode: ProxyModeSystem}
}

// UnmarshalJSON ensures omitted or empty mode defaults to ProxyModeSystem.
func (p *ProxySettings) UnmarshalJSON(data []byte) error {
	type alias ProxySettings
	aux := alias{Mode: ProxyModeSystem}
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if aux.Mode == "" {
		aux.Mode = ProxyModeSystem
	}
	*p = ProxySettings(aux)
	return nil
}
