package dialogs

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
	"github.com/Yangshifu1024/GitWave/internal/version"
)

func TestAboutDialogLegacyLayoutAndLiveLocaleHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	st.OpenDialog(state.DialogAbout)

	tt := ui.NewTester(func() {
		ui.Box().Children(func() {
			AboutDialog(st)
		})
	}, 640, 480)
	t.Cleanup(tt.Close)

	if !tt.HasText("About GitWave") || !tt.HasText("GitWave") || !tt.HasText(version.Display()) || !tt.HasText("App Data") || !tt.HasText("GitHub") {
		t.Fatalf("expected legacy about dialog texts, texts=%q", tt.Texts())
	}
	if tt.HasText("SQLite") || tt.HasText("Pure Go") {
		t.Fatalf("unexpected debug card text in about dialog, texts=%q", tt.Texts())
	}

	st.Locale.SetLocale("zh-CN")
	tt.Frame()
	if !tt.HasText("关于 GitWave") || !tt.HasText("应用数据") {
		t.Fatalf("expected zh-CN live update in about dialog, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
