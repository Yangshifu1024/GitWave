package settings

import (
	"context"
	"path/filepath"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func TestSettingsViewSectionsAndThemeUpdateHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	commitTpl := "custom commit prompt"
	conflictTpl := "custom conflict prompt"
	prTpl := "custom pr prompt"
	healthTpl := "custom health prompt"
	st.ActiveWorkspace.Set(&domain.Workspace{
		ID:   "ws-1",
		Name: "Work",
		Settings: domain.WorkspaceSettings{
			AIOffline: true,
			PromptTemplates: domain.PromptTemplates{
				Commit:   &commitTpl,
				Conflict: &conflictTpl,
				PR:       &prTpl,
				Health:   &healthTpl,
			},
		},
		Repos: []domain.RepoRef{
			{
				ID:               "repo-1",
				WorkspaceID:      "ws-1",
				Path:             "/tmp/repo",
				Status:           domain.RepoStatusActive,
				SettingsOverride: &domain.WorkspaceSettings{AIOffline: true},
			},
		},
	})
	st.ActiveRepoID.Set("repo-1")
	closed := false

	tt := ui.NewTester(func() {
		View(st, func() { closed = true })()
		HooksDialog(st)
		IgnoreRulesDialog(st)
		IgnoreFileDialog(st)
		LFSDialog(st)
		HealthDialog(st)
	}, 840, 620)
	t.Cleanup(tt.Close)

	// 6 navigation sections present, and no bottom Close button in sidebar rail
	if !tt.HasText("General") || !tt.HasText("Appearance") || !tt.HasText("Keyboard shortcuts") || !tt.HasText("AI") || !tt.HasText("Network") || !tt.HasText("SSH Keys") {
		t.Fatalf("expected 6-section settings rail, texts=%q", tt.Texts())
	}
	if tt.HasText("Close") {
		t.Fatalf("expected bottom Close button to be removed, texts=%q", tt.Texts())
	}
	if !tt.HasText("English") || !tt.HasText("System") {
		t.Fatalf("expected readable UI/AI language select labels, texts=%q", tt.Texts())
	}

	// Switch to Appearance and test Liquid Glass + Font size dynamic update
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
	st.Theme.UISize.Set(15)
	tt.Frame()
	if st.Theme.UISize.Peek() != 15 {
		t.Fatalf("UISize = %v, want 15", st.Theme.UISize.Peek())
	}

	// Switch to AI and verify 3 sub-tabs + unconfigured hides details + fallback add/remove
	if err := tt.Click("AI"); err != nil {
		t.Fatalf("click AI section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Provider") || !tt.HasText("Fallback providers") || !tt.HasText("Workspace preferences") || !tt.HasText("No provider") {
		t.Fatalf("expected AI 3-segment sub-navigation & unconfigured state, texts=%q", tt.Texts())
	}
	if tt.HasText("Save key") {
		t.Fatalf("expected API key fields hidden when provider is unconfigured, texts=%q", tt.Texts())
	}

	if err := tt.Click("Fallback providers"); err != nil {
		t.Fatalf("click Fallback providers sub-tab: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Add fallback") {
		t.Fatalf("expected Add fallback button, texts=%q", tt.Texts())
	}
	if err := tt.Click("Add fallback"); err != nil {
		t.Fatalf("click Add fallback: %v", err)
	}
	tt.Frame()
	if !tt.HasText("#1") || !tt.HasText("Move up") || !tt.HasText("Move down") || !tt.HasText("Remove") {
		t.Fatalf("expected fallback card with reorder/remove buttons, texts=%q", tt.Texts())
	}
	if err := tt.Click("Remove"); err != nil {
		t.Fatalf("click Remove fallback: %v", err)
	}
	tt.Frame()
	if tt.HasText("#1") {
		t.Fatalf("expected fallback card removed, texts=%q", tt.Texts())
	}

	// Switch to Network and verify legacy 3-card layout + on-demand manual URL expansion
	if err := tt.Click("Network"); err != nil {
		t.Fatalf("click Network section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Follow system") || !tt.HasText("Manual") || !tt.HasText("Off") || !tt.HasText("No system proxy detected") {
		t.Fatalf("expected 3 proxy mode cards and system proxy status, texts=%q", tt.Texts())
	}
	if tt.HasText("Save Proxy Settings") {
		t.Fatalf("expected manual proxy save button hidden in system mode, texts=%q", tt.Texts())
	}
	if err := tt.Click("Manual"); err != nil {
		t.Fatalf("click Manual proxy mode: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Proxy address") || !tt.HasText("Save Proxy Settings") {
		t.Fatalf("expected manual proxy address field and save button, texts=%q", tt.Texts())
	}
	if err := tt.Click("Off"); err != nil {
		t.Fatalf("click Off proxy mode: %v", err)
	}
	tt.Frame()
	if tt.HasText("Save Proxy Settings") {
		t.Fatalf("expected manual proxy save button hidden in Off mode, texts=%q", tt.Texts())
	}

	// Switch to SSH Keys and verify on-demand Add / Test inline forms & Esc dismissal
	if err := tt.Click("SSH Keys"); err != nil {
		t.Fatalf("click SSH Keys section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Refresh") || !tt.HasText("Test SSH connection") || !tt.HasText("Add SSH key") {
		t.Fatalf("expected SSH toolbar actions, texts=%q", tt.Texts())
	}
	if err := tt.Click("Test SSH connection"); err != nil {
		t.Fatalf("click Test SSH connection: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Host") || !tt.HasText("User") || !tt.HasText("Run test") {
		t.Fatalf("expected inline SSH test form, texts=%q", tt.Texts())
	}
	// First Escape dismisses inline form instead of closing Settings window
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if closed || tt.HasText("Run test") {
		t.Fatalf("expected Esc to dismiss inline SSH form without closing window (closed=%v), texts=%q", closed, tt.Texts())
	}

	// Live locale switch updates Settings rail & active section pane immediately.
	st.Locale.SetLocale("zh-CN")
	tt.Frame()
	if !tt.HasText("通用") || !tt.HasText("外观") || !tt.HasText("键盘快捷键") || !tt.HasText("网络") || !tt.HasText("SSH 密钥") {
		t.Fatalf("expected zh-CN live update in settings, texts=%q", tt.Texts())
	}
	if tt.HasText("关闭") {
		t.Fatalf("expected no bottom zh-CN Close button, texts=%q", tt.Texts())
	}

	if err := tt.Click("网络"); err != nil {
		t.Fatalf("click zh-CN 网络 section: %v", err)
	}
	tt.Frame()
	if !tt.HasText("跟随系统") || !tt.HasText("手动") {
		t.Fatalf("expected zh-CN network cards, texts=%q", tt.Texts())
	}

	// Escape when no inline form is open invokes onClose
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if !closed {
		t.Fatal("expected Esc to invoke onClose when no inline form is open")
	}

	for _, loc := range tt.Untracked() {
		if !strings.Contains(loc, "github.com/egoist/mygo") {
			t.Errorf("untracked signal read: %s", loc)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestSettingsAIProviderSwitchingAndSSHAddFormHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))

	tt := ui.NewTester(View(st, nil), 840, 620)
	t.Cleanup(tt.Close)

	// Switch to AI -> Provider tab and exercise OpenAI vs Ollama fields
	if err := tt.Click("AI"); err != nil {
		t.Fatalf("click AI: %v", err)
	}
	tt.Frame()

	// Select OpenAI from provider dropdown
	if err := tt.Click("No provider"); err != nil {
		t.Fatalf("open provider dropdown: %v", err)
	}
	tt.Frame()
	if err := tt.Click("OpenAI"); err != nil {
		t.Fatalf("select OpenAI: %v", err)
	}
	tt.Frame()
	if !tt.HasText("API key") || !tt.HasText("Save Key") || !tt.HasText("Clear stored key") || !tt.HasText("No Key") {
		t.Fatalf("expected OpenAI API key controls and status badge, texts=%q", tt.Texts())
	}

	// Switch to Ollama -> API key fields hidden, Detect Ollama visible
	if err := tt.Click("OpenAI"); err != nil {
		t.Fatalf("open provider dropdown again: %v", err)
	}
	tt.Frame()
	if err := tt.Click("Ollama"); err != nil {
		t.Fatalf("select Ollama: %v", err)
	}
	tt.Frame()
	if tt.HasText("Save Key") || !tt.HasText("Detect Ollama") {
		t.Fatalf("expected Ollama to hide API key fields and show Detect Ollama, texts=%q", tt.Texts())
	}

	// Switch to SSH Keys -> open Add SSH key inline form
	if err := tt.Click("SSH Keys"); err != nil {
		t.Fatalf("click SSH Keys: %v", err)
	}
	tt.Frame()
	if err := tt.Click("Add SSH key"); err != nil {
		t.Fatalf("click Add SSH key: %v", err)
	}
	tt.Frame()
	if !tt.HasText("Key path") || !tt.HasText("Browse") {
		t.Fatalf("expected Add SSH key inline form, texts=%q", tt.Texts())
	}
	if err := tt.Click("Cancel"); err != nil {
		t.Fatalf("click Cancel: %v", err)
	}
	tt.Frame()
	if tt.HasText("Key path") {
		t.Fatalf("expected Add SSH key form dismissed after Cancel, texts=%q", tt.Texts())
	}

	for _, loc := range tt.Untracked() {
		if !strings.Contains(loc, "github.com/egoist/mygo") {
			t.Errorf("untracked signal read: %s", loc)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestSettingsFontSizeAndWorkspaceSettingsPersistenceRoundtrip(t *testing.T) {
	ctx := context.Background()
	db, err := storage.OpenAt(filepath.Join(t.TempDir(), "state.db"))
	if err != nil {
		t.Fatalf("storage.OpenAt: %v", err)
	}
	t.Cleanup(func() { _ = db.Close() })

	appCtx, err := app.NewAppContext(app.Options{
		Workspaces: storage.NewSQLiteWorkspaceRepo(db),
		Settings:   storage.NewSQLiteAppSettingsRepo(db),
	})
	if err != nil {
		t.Fatalf("NewAppContext: %v", err)
	}
	t.Cleanup(func() { _ = appCtx.Close() })

	ws, err := appCtx.CreateWorkspace(ctx, "Persist WS")
	if err != nil {
		t.Fatalf("CreateWorkspace: %v", err)
	}

	st := state.NewAppState(appCtx, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 16, 12))
	st.ActiveWorkspace.Set(&ws)

	tt := ui.NewTester(View(st, nil), 840, 1200)
	t.Cleanup(tt.Close)

	// 1. Select Glass style + Apply Fonts in Appearance and verify BootstrapPreferences restores both cleanly
	if err := tt.Click("Appearance"); err != nil {
		t.Fatalf("click Appearance: %v", err)
	}
	tt.Frame()
	if err := tt.Click("Glass"); err != nil {
		t.Fatalf("click Glass: %v", err)
	}
	tt.Frame()
	if err := tt.Click("Apply Fonts"); err != nil {
		t.Fatalf("click Apply Fonts: %v", err)
	}
	tt.Frame()

	reloaded := state.NewAppState(appCtx, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	reloaded.BootstrapPreferences()
	if got := reloaded.Theme.Style.Peek(); got != theme.StyleGlass {
		t.Fatalf("reloaded Style = %q, want %q", got, theme.StyleGlass)
	}
	if got := reloaded.Theme.UISize.Peek(); got != 16 {
		t.Fatalf("reloaded UISize = %v, want 16 (must not shrink via legacy 0.75x scaling)", got)
	}

	// 2. Toggle workspace offline mode in AI -> Workspace preferences and Save -> verify in-memory & SQLite sync
	if err := tt.Click("AI"); err != nil {
		t.Fatalf("click AI: %v", err)
	}
	tt.Frame()
	if err := tt.Click("Workspace preferences"); err != nil {
		t.Fatalf("click Workspace preferences: %v", err)
	}
	tt.Frame()
	if err := tt.Click("Enable AI offline mode for this workspace"); err != nil {
		t.Fatalf("toggle workspace offline mode: %v", err)
	}
	tt.Frame()
	if err := tt.Click("Save"); err != nil {
		t.Fatalf("click Save workspace settings: %v", err)
	}
	tt.Frame()

	if cur := st.ActiveWorkspace.Peek(); cur == nil || !cur.Settings.AIOffline {
		t.Fatalf("expected in-memory ActiveWorkspace.Settings.AIOffline=true after save, got %+v", cur)
	}
	persisted, err := appCtx.GetWorkspace(ctx, ws.ID)
	if err != nil || persisted == nil || !persisted.Settings.AIOffline {
		t.Fatalf("expected SQLite workspace Settings.AIOffline=true, got (%+v, %v)", persisted, err)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
