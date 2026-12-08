package dialogs

import (
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
	"github.com/Yangshifu1024/GitWave/internal/version"
)

func TestAboutWindowViewLayoutAndLiveLocaleHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	closed := false

	tt := ui.NewTester(AboutView(st, func() { closed = true }), 440, 320)
	t.Cleanup(tt.Close)

	if !tt.HasText("About GitWave") || !tt.HasText("GitWave") || !tt.HasText(version.Display()) || !tt.HasText("App Data") || !tt.HasText("GitHub") {
		t.Fatalf("expected legacy about window texts, texts=%q", tt.Texts())
	}
	wantCommitEN := "Commit: " + version.CommitDisplay()
	wantTimeEN := "Built: " + version.BuildTimeDisplay()
	if !tt.HasText(wantCommitEN) || !tt.HasText(wantTimeEN) {
		t.Fatalf("expected commit (%q) and build time (%q) in about window, texts=%q", wantCommitEN, wantTimeEN, tt.Texts())
	}
	if tt.HasText("Local-first") {
		t.Fatalf("unexpected removed slogan in about window, texts=%q", tt.Texts())
	}
	if tt.HasText("Close") {
		t.Fatalf("expected no inline Close button when using native window chrome, texts=%q", tt.Texts())
	}
	if tt.HasText("SQLite") || tt.HasText("Pure Go") {
		t.Fatalf("unexpected debug card text in about window, texts=%q", tt.Texts())
	}

	st.Locale.SetLocale("zh-CN")
	tt.Frame()
	if !tt.HasText("关于 GitWave") || !tt.HasText("应用数据") {
		t.Fatalf("expected zh-CN live update in about window, texts=%q", tt.Texts())
	}
	wantCommitZH := "提交：" + version.CommitDisplay()
	wantTimeZH := "编译时间：" + version.BuildTimeDisplay()
	if !tt.HasText(wantCommitZH) || !tt.HasText(wantTimeZH) {
		t.Fatalf("expected zh-CN commit (%q) and build time (%q) in about window, texts=%q", wantCommitZH, wantTimeZH, tt.Texts())
	}
	if tt.HasText("本地优先") {
		t.Fatalf("unexpected removed zh-CN slogan in about window, texts=%q", tt.Texts())
	}
	if tt.HasText("关闭") {
		t.Fatalf("expected no inline zh-CN Close button, texts=%q", tt.Texts())
	}

	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if !closed {
		t.Fatal("expected Esc to invoke onClose in AboutView")
	}

	for _, u := range tt.Untracked() {
		if !strings.Contains(u, "github.com/egoist/mygo") {
			t.Errorf("untracked signal read: %s", u)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestOpenAndCloseAboutWindowHeadlessNoOp(t *testing.T) {
	OpenAboutWindow(nil)
	CloseAboutWindow(nil)

	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	OpenAboutWindow(st)
	CloseAboutWindow(st)
}
