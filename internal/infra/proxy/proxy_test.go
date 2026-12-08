package proxy_test

import (
	"net/http"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/infra/proxy"
)

func TestProxyModesNormalizationAndMasking(t *testing.T) {
	mgr := proxy.NewManager()

	// Manual mode auto-prepends scheme & trims trailing slash
	raw := "127.0.0.1:7890/"
	if err := mgr.Apply(domain.ProxySettings{
		Mode:      domain.ProxyModeManual,
		ManualURL: &raw,
	}); err != nil {
		t.Fatalf("Apply manual: %v", err)
	}
	snap := mgr.Snapshot()
	if snap.HTTPProxy != "http://127.0.0.1:7890" || snap.HTTPSProxy != "http://127.0.0.1:7890" {
		t.Fatalf("unexpected snapshot: %+v", snap)
	}

	req, _ := http.NewRequest(http.MethodGet, "https://github.com/repo", nil)
	proxyURL, err := mgr.HTTPProxyFunc()(req)
	if err != nil || proxyURL == nil || proxyURL.String() != "http://127.0.0.1:7890" {
		t.Fatalf("HTTPProxyFunc = (%v, %v)", proxyURL, err)
	}

	// Off mode clears proxies
	if err := mgr.Apply(domain.ProxySettings{Mode: domain.ProxyModeOff}); err != nil {
		t.Fatalf("Apply off: %v", err)
	}
	if !mgr.GitProxyConfig().Clear {
		t.Fatal("expected Clear=true in ProxyModeOff")
	}

	// Invalid manual URL fails
	bad := "://bad"
	if err := mgr.Apply(domain.ProxySettings{Mode: domain.ProxyModeManual, ManualURL: &bad}); err == nil {
		t.Fatal("expected invalid URL error")
	}

	// MaskProxyURL hides password
	masked := proxy.MaskProxyURL("http://alice:topsecret@127.0.0.1:7890")
	if strings.Contains(masked, "topsecret") || !strings.Contains(masked, "alice") {
		t.Fatalf("unexpected masked URL: %q", masked)
	}
}
