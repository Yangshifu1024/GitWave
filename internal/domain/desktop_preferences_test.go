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

func TestLayoutRatiosClamp(t *testing.T) {
	var ratios domain.LayoutRatios
	ratios.Set(domain.DividerNavigator, domain.DividerNavigator.Clamp(0.9))
	if got := ratios.Get(domain.DividerNavigator); got != 0.32 {
		t.Fatalf("got %v, want 0.32", got)
	}
	if got := ratios.Get(domain.DividerHistory); got != 0.42 {
		t.Fatalf("got %v, want 0.42", got)
	}
	if got := domain.DividerNavigator.Clamp(float32(math.NaN())); got != 0.178 {
		t.Fatalf("got %v, want 0.178", got)
	}

	if got := ratios.Get(domain.DividerSidebarRepos); got != 0.38 {
		t.Fatalf("DividerSidebarRepos default = %v, want 0.38", got)
	}
	if got := domain.DividerSidebarRepos.Clamp(0.01); got != 0.12 {
		t.Fatalf("DividerSidebarRepos min clamp = %v, want 0.12", got)
	}
	if got := domain.DividerSidebarRepos.Clamp(0.95); got != 0.75 {
		t.Fatalf("DividerSidebarRepos max clamp = %v, want 0.75", got)
	}
	if got := domain.DividerSidebarRepos.Clamp(float32(math.NaN())); got != 0.38 {
		t.Fatalf("DividerSidebarRepos NaN clamp = %v, want 0.38", got)
	}
	if got := domain.DividerSidebarRepos.Clamp(float32(math.Inf(1))); got != 0.38 {
		t.Fatalf("DividerSidebarRepos +Inf clamp = %v, want 0.38", got)
	}
	if got := domain.DividerSidebarRepos.Clamp(float32(math.Inf(-1))); got != 0.38 {
		t.Fatalf("DividerSidebarRepos -Inf clamp = %v, want 0.38", got)
	}

	var legacy domain.LayoutRatios
	if err := json.Unmarshal([]byte(`{"navigator":0.2}`), &legacy); err != nil {
		t.Fatalf("unmarshal legacy layout: %v", err)
	}
	if legacy.SidebarRepos != nil || legacy.Get(domain.DividerSidebarRepos) != 0.38 {
		t.Fatalf("expected nil SidebarRepos falling back to 0.38, got ptr=%v val=%v", legacy.SidebarRepos, legacy.Get(domain.DividerSidebarRepos))
	}
	legacyRaw, err := json.Marshal(legacy)
	if err != nil {
		t.Fatalf("marshal legacy layout: %v", err)
	}
	if string(legacyRaw) != `{"navigator":0.2,"history":null,"history_files":null,"changes_files":null,"changes_editor":null}` {
		t.Fatalf("expected nil sidebar_repos omitted, got %s", string(legacyRaw))
	}

	ratios.Set(domain.DividerSidebarRepos, 0.55)
	raw, err := json.Marshal(ratios)
	if err != nil {
		t.Fatalf("marshal ratios: %v", err)
	}
	var roundtrip domain.LayoutRatios
	if err := json.Unmarshal(raw, &roundtrip); err != nil {
		t.Fatalf("unmarshal ratios: %v", err)
	}
	if got := roundtrip.Get(domain.DividerSidebarRepos); got != 0.55 {
		t.Fatalf("DividerSidebarRepos roundtrip = %v, want 0.55", got)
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
