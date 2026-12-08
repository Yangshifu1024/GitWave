package domain_test

import (
	"encoding/json"
	"math"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestFontPreferenceNormalize(t *testing.T) {
	if got := domain.FontSansSize.Normalize(" 24 "); got != "20" {
		t.Fatalf("got %q, want 20", got)
	}
	if got := domain.FontSansSize.Normalize("8"); got != "12" {
		t.Fatalf("got %q, want 12", got)
	}
	if got := domain.FontMonoSize.Normalize(" 26 "); got != "20" {
		t.Fatalf("got %q, want 20", got)
	}
	if got := domain.FontMonoSize.Normalize("NaN"); got != "" {
		t.Fatalf("got %q, want empty", got)
	}
	if got := domain.FontMono.Normalize("  JetBrains Mono  "); got != "JetBrains Mono" {
		t.Fatalf("got %q", got)
	}
}

func TestLayoutRatiosFromLegacyAndClamp(t *testing.T) {
	ratios := domain.LayoutRatiosFromLegacy([]domain.LegacyRatioEntry{
		{Name: "navigator", Percent: 90},
		{Name: "unknown", Percent: 50},
		{Name: "changes-files", Percent: float32(math.NaN())},
	})
	if ratios == nil {
		t.Fatal("expected non-nil ratios")
	}
	if got := ratios.Get(domain.DividerNavigator); got != 0.32 {
		t.Fatalf("got %v, want 0.32", got)
	}
	if got := ratios.Get(domain.DividerHistory); got != 0.42 {
		t.Fatalf("got %v, want 0.42", got)
	}
	if got := domain.DividerNavigator.Clamp(float32(math.NaN())); got != 0.178 {
		t.Fatalf("got %v, want 0.178", got)
	}
}

func TestProxySettingsDefaultsAndRoundtrip(t *testing.T) {
	var p domain.ProxySettings
	if err := json.Unmarshal([]byte(`{}`), &p); err != nil {
		t.Fatalf("unmarshal empty: %v", err)
	}
	if p.Mode != domain.ProxyModeSystem {
		t.Fatalf("got %q, want system", p.Mode)
	}
	if err := json.Unmarshal([]byte(`{"mode":"off"}`), &p); err != nil {
		t.Fatalf("unmarshal off: %v", err)
	}
	if p.Mode != domain.ProxyModeOff {
		t.Fatalf("got %q, want off", p.Mode)
	}
}
