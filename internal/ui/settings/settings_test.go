package settings

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func TestSettingsModalTabsAndThemeUpdateHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	st.OpenDialog(state.DialogSettings)

	tt := ui.NewTester(func() {
		Dialog(st)
		HooksDialog(st)
		IgnoreRulesDialog(st)
		IgnoreFileDialog(st)
		LFSDialog(st)
		HealthDialog(st)
	}, 900, 700)
	t.Cleanup(tt.Close)

	if !tt.HasText("General") || !tt.HasText("Appearance") || !tt.HasText("Keyboard shortcuts") || !tt.HasText("AI") || !tt.HasText("Network") || !tt.HasText("SSH Keys") {
		t.Fatalf("expected 6-section settings rail, texts=%q", tt.Texts())
	}
	if !tt.HasText("English") || !tt.HasText("System") || tt.HasText("system") {
		t.Fatalf("expected readable UI/AI language select labels (not raw en/system), texts=%q", tt.Texts())
	}

	if err := tt.Click("Appearance"); err != nil {
		t.Fatalf("click Appearance section: %v", err)
	}
	tt.Frame()

	if err := tt.Click("Liquid Glass"); err != nil {
		t.Fatalf("click Liquid Glass segment: %v", err)
	}
	tt.Frame()
	if st.Theme.Palette.Peek().Style != theme.StyleLiquidGlass {
		t.Fatalf("style = %q, want liquid_glass", st.Theme.Palette.Peek().Style)
	}

	if err := tt.Click("AI"); err != nil {
		t.Fatalf("click AI section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Provider") || !tt.HasText("Fallback providers") || !tt.HasText("Workspace") || !tt.HasText("OpenAI") {
		t.Fatalf("expected AI 3-segment sub-navigation & readable OpenAI label, texts=%q", tt.Texts())
	}

	// Live locale switch updates Settings rail & active section pane immediately.
	st.Locale.SetLocale("zh-CN")
	tt.Frame()
	if !tt.HasText("通用") || !tt.HasText("外观") || !tt.HasText("键盘快捷键") || !tt.HasText("网络") || !tt.HasText("SSH 密钥") || !tt.HasText("备用提供商") {
		t.Fatalf("expected zh-CN live update in settings, texts=%q", tt.Texts())
	}
	if err := tt.Click("通用"); err != nil {
		t.Fatalf("click zh-CN 通用 section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("中文") || !tt.HasText("跟随系统") {
		t.Fatalf("expected zh-CN readable language select labels, texts=%q", tt.Texts())
	}
	if err := tt.Click("网络"); err != nil {
		t.Fatalf("click zh-CN 网络 section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("跟随系统") {
		t.Fatalf("expected zh-CN proxy mode select label, texts=%q", tt.Texts())
	}
	if err := tt.Click("外观"); err != nil {
		t.Fatalf("click zh-CN 外观 section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("液态玻璃") {
		t.Fatalf("expected zh-CN Appearance pane texts, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
