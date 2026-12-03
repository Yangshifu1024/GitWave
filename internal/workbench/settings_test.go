package workbench

import (
	"path/filepath"
	"strings"
	"testing"
	"time"

	"gitwave.work/internal/workspace"

	"github.com/nsgo-dev/nsgo/core"
)

func settingsStore(t *testing.T) *workspace.Store {
	t.Helper()
	repo, git := historyRepository(t)
	git("", "commit", "--allow-empty", "-m", "Settings test repository")
	store, err := workspace.Open(t.Context(), filepath.Join(t.TempDir(), "state.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { store.Close() })
	if _, err := store.CreateWithRepos(t.Context(), "Desktop settings", []string{repo}); err != nil {
		t.Fatal(err)
	}
	return store
}

func TestNativeDesktopSettingsApplyToWindowAndMenus(t *testing.T) {
	store := settingsStore(t)
	app, _ := refreshApp(t, store, "")
	const timeout = 10 * time.Second
	app.WaitFor("label:/^Settings test repository,/", timeout)
	initialBar := app.Find("id:custom-titlebar").Style.Background
	app.Key("mod+,")
	app.WaitFor("id:settings-general", timeout)
	app.WaitFor("id:settings-ai-language-2", timeout)
	if app.Exists("id:settings-check-updates") || app.Exists("label:Check for Updates") {
		t.Fatal("General settings still offers a manual update check")
	}
	if got := app.Find("id:settings-ai-language-2").Style.Cursor; got != core.CursorPointer {
		t.Fatalf("language option cursor = %v, want pointer", got)
	}
	app.Press("id:settings-ai-language-2")
	app.WaitFor("text:日本語", timeout)
	app.WaitFor("id:settings-ui-language-1", timeout)
	app.Press("id:settings-ui-language-1")
	app.WaitFor("label:历史", timeout)
	app.WaitFor("label:界面语言", timeout)
	app.Press("id:settings-appearance")
	app.WaitFor("label:深色", timeout)
	app.Focus("id:settings-theme-system")
	app.Key("left")
	app.WaitUntil(timeout, func() bool {
		return app.Find("id:custom-titlebar").Style.Background == core.RGB(0x262628) && app.Find("id:settings-theme-dark").Focused
	})
	app.Key("right")
	app.WaitUntil(timeout, func() bool {
		return app.Find("id:custom-titlebar").Style.Background == initialBar && app.Find("id:settings-theme-system").Focused
	})
	app.Press("id:settings-theme-dark")
	app.WaitUntil(timeout, func() bool { return app.Find("id:settings-theme-dark").Props.Checked })
	app.Focus("id:settings-palette-native-blue")
	app.Key("right")
	app.WaitUntil(timeout, func() bool {
		return app.Find("id:custom-titlebar").Style.Background == core.RGB(0x161b20) && app.Find("id:settings-palette-tide").Focused
	})
	app.Key("left")
	app.WaitUntil(timeout, func() bool {
		return app.Find("id:custom-titlebar").Style.Background == core.RGB(0x262628) && app.Find("id:settings-palette-native-blue").Focused
	})
	app.Press("id:settings-theme-system")
	app.WaitUntil(timeout, func() bool {
		prefs, err := store.DesktopPreferences(t.Context())
		return err == nil && prefs.Theme == workspace.SystemTheme && app.Find("id:custom-titlebar").Style.Background == initialBar
	})
	app.Press("label:关闭")
	app.WaitForGone("id:settings-dialog", timeout)
	app.ChooseMenu("GitWave", "设置…")
	app.WaitFor("label:界面语言", timeout)
	app.WaitFor("text:日本語", timeout)
	got, err := store.DesktopPreferences(t.Context())
	if err != nil || got.UILanguage != "zh-CN" || got.AILanguage != "ja" || got.Palette != workspace.NativeBlue {
		t.Fatalf("saved window settings = %+v, %v", got, err)
	}
}

func TestNativeDesktopSettingsWaitsForAmendConfirmation(t *testing.T) {
	app, _ := refreshApp(t, settingsStore(t), "")
	const timeout = 10 * time.Second
	const settings, amend = "id:settings-dialog", "id:amend-confirmation"
	app.WaitFor("label:/^Settings test repository,/", timeout)
	app.Press("id:navigate-changes")
	app.WaitFor("id:open-amend", timeout)
	app.Press("id:open-amend")
	app.WaitFor(amend, timeout)
	app.ChooseMenu("GitWave", "Settings…")
	if app.Exists(settings) || !app.Exists(amend) {
		t.Fatal("Settings interrupted the commit amend confirmation")
	}
	app.Key("escape")
	app.WaitForGone(amend, timeout)
	app.ChooseMenu("GitWave", "Settings…")
	app.WaitFor(settings, timeout)
}

func TestNativeDesktopSettingsLoadsSavedPreferencesOnLaunch(t *testing.T) {
	store := settingsStore(t)
	for key, value := range map[workspace.DesktopPreference]string{
		workspace.UILanguagePreference: "zh-CN", workspace.AILanguagePreference: "ko",
		workspace.ThemePreference: workspace.DarkTheme, workspace.PalettePreference: workspace.TideStudio,
		workspace.UIFontPreference: "Arial", workspace.UIFontSizePreference: "20",
	} {
		if _, err := store.SaveDesktopPreference(t.Context(), key, value); err != nil {
			t.Fatal(err)
		}
	}
	app, _ := refreshApp(t, store, "")
	const timeout = 10 * time.Second
	app.WaitFor("label:历史", timeout)
	app.WaitFor("label:/^Settings test repository,/", timeout)
	if got := app.Find("id:custom-titlebar").Style.Background; got != core.RGB(0x161b20) {
		t.Fatalf("launch title bar = %v", got)
	}
	if font := app.Find("id:navigate-history >> text:历史").TextStyle.Font; font.Size != 17.5 || !strings.HasPrefix(font.Family, "Arial") {
		t.Fatalf("launch interface font = %+v", font)
	}
	app.Key("mod+,")
	app.WaitFor("label:界面语言", timeout)
	app.WaitFor("text:한국어", timeout)
	app.Press("id:settings-appearance")
	if !app.Find("id:settings-theme-dark").Props.Checked || !app.Find("id:settings-palette-tide").Props.Checked {
		t.Fatal("saved appearance choices were not selected")
	}
}

func TestNativeDesktopSettingsFontsApplyAndReset(t *testing.T) {
	store := settingsStore(t)
	state, err := store.Load(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	writeRepositoryFixtureFile(t, state.Repo.Path, "font-example.txt", "Hello fonts\n")
	app, _ := refreshApp(t, store, "")
	const timeout = 10 * time.Second
	const family, size = "id:settings-font-code-family", "id:settings-font-code-size"
	app.WaitFor("label:/^Settings test repository,/", timeout)
	app.Press("id:navigate-changes")
	app.WaitFor("label:Unstaged · font-example.txt", timeout)
	app.Press("label:Unstaged · font-example.txt")
	app.WaitFor("text:Hello fonts", timeout)
	app.Key("mod+,")
	app.WaitFor("id:settings-general", timeout)
	app.Press("id:settings-appearance")
	app.WaitFor(family, timeout)
	app.Type(family, "\"Menlo\",  Consolas")
	app.Key("enter")
	app.WaitUntil(timeout, func() bool {
		prefs, err := store.DesktopPreferences(t.Context())
		return err == nil && prefs.Fonts.Code == "Menlo, Consolas"
	})
	app.WaitFor(size, timeout)
	app.Type(size, "25")
	preview := "id:settings-font-code-preview"
	app.WaitUntil(timeout, func() bool { return app.Find(preview).TextStyle.Font.Size == 20 })
	app.Key("enter")
	app.WaitUntil(timeout, func() bool {
		prefs, err := store.DesktopPreferences(t.Context())
		return err == nil && prefs.Fonts.CodeSize == "20"
	})
	app.Press("id:settings-dialog >> label:Close")
	app.WaitForGone("id:settings-dialog", timeout)
	app.WaitUntil(timeout, func() bool { return app.Find("text:Hello fonts").TextStyle.Font.Size == 20 })
	app.Key("mod+,")
	app.WaitFor("id:settings-general", timeout)
	app.Press("id:settings-appearance")
	app.WaitFor(size+"-reset", timeout)
	app.Press(size + "-reset")
	app.WaitUntil(timeout, func() bool {
		prefs, err := store.DesktopPreferences(t.Context())
		return err == nil && prefs.Fonts.CodeSize == "" && prefs.Fonts.Code == "Menlo, Consolas"
	})
}
