package proxy

import (
	"net/http"
	"net/url"
	"strings"
	"sync/atomic"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// ResolvedProxy holds the effective HTTP/HTTPS/NO_PROXY snapshot for HTTP clients and Git CLI.
type ResolvedProxy struct {
	HTTPProxy  string
	HTTPSProxy string
	NOProxy    string
	Clear      bool
}

// Manager maintains an atomic proxy configuration snapshot shared by AI HTTP and Git CLI.
type Manager struct {
	snapshot atomic.Pointer[ResolvedProxy]
}

// NewManager initializes a Manager with ProxyModeSystem resolved.
func NewManager() *Manager {
	m := &Manager{}
	_ = m.Apply(domain.DefaultProxySettings())
	return m
}

// NormalizeProxyURL ensures a manual proxy URL has a valid scheme and host, trimming trailing slashes.
func NormalizeProxyURL(raw string) (string, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return "", domain.NewProtocolError(errcodes.UsecaseProxyURLInvalid, "proxy URL cannot be empty")
	}
	if !strings.Contains(trimmed, "://") {
		trimmed = "http://" + trimmed
	}
	parsed, err := url.Parse(trimmed)
	if err != nil || parsed.Host == "" || parsed.Hostname() == "" {
		return "", domain.NewProtocolError(errcodes.UsecaseProxyURLInvalid, "invalid proxy URL")
	}
	switch strings.ToLower(parsed.Scheme) {
	case "http", "https", "socks5", "socks5h":
	default:
		return "", domain.NewProtocolError(errcodes.UsecaseProxyURLInvalid, "unsupported proxy URL scheme")
	}
	return strings.TrimRight(parsed.String(), "/"), nil
}

// MaskProxyURL redacts any embedded password in rawURL for safe logging.
func MaskProxyURL(raw string) string {
	parsed, err := url.Parse(raw)
	if err != nil || parsed.User == nil {
		return raw
	}
	if _, hasPw := parsed.User.Password(); hasPw {
		parsed.User = url.UserPassword(parsed.User.Username(), "***")
		return parsed.String()
	}
	return raw
}

// Apply resolves settings into a fresh atomic snapshot.
func (m *Manager) Apply(settings domain.ProxySettings) error {
	var resolved ResolvedProxy
	switch settings.Mode {
	case domain.ProxyModeOff:
		resolved = ResolvedProxy{Clear: true}
	case domain.ProxyModeManual:
		raw := ""
		if settings.ManualURL != nil {
			raw = *settings.ManualURL
		}
		norm, err := NormalizeProxyURL(raw)
		if err != nil {
			return err
		}
		resolved = ResolvedProxy{
			HTTPProxy:  norm,
			HTTPSProxy: norm,
		}
	default:
		resolved = detectSystemProxy()
	}
	m.snapshot.Store(&resolved)
	return nil
}

// DetectSystemProxy inspects OS/environment proxy settings directly without modifying Manager state.
func DetectSystemProxy() ResolvedProxy {
	return detectSystemProxy()
}

// Snapshot returns the current resolved proxy settings.
func (m *Manager) Snapshot() ResolvedProxy {
	if p := m.snapshot.Load(); p != nil {
		return *p
	}
	return ResolvedProxy{}
}

// GitProxyConfig converts the current snapshot for oscommands.GitCmdBuilder.ProxyFunc.
func (m *Manager) GitProxyConfig() oscommands.ProxyConfig {
	s := m.Snapshot()
	return oscommands.ProxyConfig{
		HTTPProxy:  s.HTTPProxy,
		HTTPSProxy: s.HTTPSProxy,
		NOProxy:    s.NOProxy,
		Clear:      s.Clear,
	}
}

// HTTPProxyFunc returns an http.Transport Proxy callback reading the latest atomic snapshot.
func (m *Manager) HTTPProxyFunc() func(*http.Request) (*url.URL, error) {
	return func(req *http.Request) (*url.URL, error) {
		snap := m.Snapshot()
		if snap.Clear {
			return nil, nil
		}
		if snap.HTTPProxy == "" && snap.HTTPSProxy == "" {
			return http.ProxyFromEnvironment(req)
		}
		if snap.NOProxy != "" && matchesNoProxy(req.URL.Hostname(), snap.NOProxy) {
			return nil, nil
		}
		target := snap.HTTPProxy
		if req.URL.Scheme == "https" && snap.HTTPSProxy != "" {
			target = snap.HTTPSProxy
		}
		if target == "" {
			return nil, nil
		}
		return url.Parse(target)
	}
}

func matchesNoProxy(host, noProxy string) bool {
	if host == "" {
		return false
	}
	lowerHost := strings.ToLower(host)
	for _, entry := range strings.Split(noProxy, ",") {
		item := strings.ToLower(strings.TrimSpace(entry))
		if item == "" {
			continue
		}
		if item == "*" || item == lowerHost {
			return true
		}
		item = strings.TrimPrefix(item, ".")
		if strings.HasSuffix(lowerHost, "."+item) {
			return true
		}
	}
	return false
}
