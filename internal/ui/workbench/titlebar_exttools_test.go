package workbench

import (
	"context"
	"math"
	"path/filepath"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/infra/exttools"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func TestAvailableToolsFiltersUninstalled(t *testing.T) {
	in := []exttools.ToolInfo{
		{ID: "zed", Name: "Zed", Available: false},
		{ID: "vscode", Name: "Visual Studio Code", Path: "/Applications/Visual Studio Code.app", Available: true},
		{ID: "wt", Name: "Windows Terminal", Available: false},
	}
	got := availableTools(in)
	if len(got) != 1 || got[0].ID != "vscode" {
		t.Fatalf("expected only available vscode, got %+v", got)
	}
}

func TestResolveEffectiveToolID(t *testing.T) {
	avail := []exttools.ToolInfo{
		{ID: "zed", Name: "Zed", Available: true},
		{ID: "goland", Name: "GoLand", Available: true},
	}
	if got := resolveEffectiveToolID("goland", avail); got != "goland" {
		t.Fatalf("expected preferred goland, got %q", got)
	}
	if got := resolveEffectiveToolID("", avail); got != "zed" {
		t.Fatalf("expected fallback to first available zed, got %q", got)
	}
	if got := resolveEffectiveToolID("uninstalled-editor", avail); got != "zed" {
		t.Fatalf("expected uninstalled preference to fall back to zed, got %q", got)
	}
	if got := resolveEffectiveToolID("zed", nil); got != "" {
		t.Fatalf("expected empty when no tools available, got %q", got)
	}
}

func TestExternalToolPreferenceKeyRoundTrip(t *testing.T) {
	db, err := storage.OpenAt(filepath.Join(t.TempDir(), "state.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })

	appCtx, err := app.NewAppContext(app.Options{
		Workspaces: storage.NewSQLiteWorkspaceRepo(db),
		Settings:   storage.NewSQLiteAppSettingsRepo(db),
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = appCtx.Close() })

	ctx := context.Background()
	if err := appCtx.SavePreference(ctx, domain.TerminalKey, "iterm2"); err != nil {
		t.Fatalf("save terminal preference: %v", err)
	}
	if err := appCtx.SavePreference(ctx, domain.EditorKey, "goland"); err != nil {
		t.Fatalf("save editor preference: %v", err)
	}

	st := state.NewAppState(appCtx, i18n.NewCatalog("en"), theme.NewStore(theme.StyleNeutral, theme.ModeSystem, "", "", 13, 12))
	st.BootstrapPreferences()

	if got := st.PreferredTerminal.Peek(); got != "iterm2" {
		t.Fatalf("expected restored PreferredTerminal=iterm2, got %q", got)
	}
	if got := st.PreferredEditor.Peek(); got != "goland" {
		t.Fatalf("expected restored PreferredEditor=goland, got %q", got)
	}
}

func TestTitleBarExternalToolsDynamicIconsHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleNeutral, theme.ModeSystem, "", "", 13, 12))
	st.DetectedTerminals.Set([]exttools.ToolInfo{
		{ID: "iterm2", Name: "iTerm2", Path: "/Applications/iTerm.app", Available: true},
		{ID: "ghostty", Name: "Ghostty", Path: "/Applications/Ghostty.app", Available: true},
	})
	st.DetectedEditors.Set([]exttools.ToolInfo{
		{ID: "vscode", Name: "Visual Studio Code", Path: "/Applications/Visual Studio Code.app", Available: true},
		{ID: "goland", Name: "GoLand", Path: "/Applications/GoLand.app", Available: true},
	})

	tt := ui.NewTester(View(st), 1200, 800)
	t.Cleanup(tt.Close)
	tt.Frame()

	for _, pair := range [][2]string{
		{"iterm2", "vscode"},
		{"ghostty", "goland"},
		{"", ""},
	} {
		st.PreferredTerminal.Set(pair[0])
		st.PreferredEditor.Set(pair[1])
		tt.Frame()
	}

	for _, loc := range tt.Untracked() {
		if !strings.Contains(loc, "github.com/egoist/mygo") {
			t.Errorf("untracked signal read in GitWave code: %s", loc)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestTitleBarSyncButtonsLoadingAndDisabledHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleNeutral, theme.ModeSystem, "", "", 13, 12))
	st.ActiveWorkspace.Set(&domain.Workspace{
		ID:   "ws-1",
		Name: "Default",
		Repos: []domain.RepoRef{
			{ID: "repo-1", WorkspaceID: "ws-1", Path: "/tmp/repo", Status: domain.RepoStatusActive},
		},
	})
	st.ActiveRepoID.Set("repo-1")
	rs := st.RepoState("repo-1")

	tt := ui.NewTester(func() {
		TitleBar(st)
	}, 1200, 120)
	t.Cleanup(tt.Close)
	tt.Frame()

	idleFetchRect, ok := tt.Find("Fetch")
	if !ok {
		t.Fatalf("expected idle Fetch rect, texts=%q", tt.Texts())
	}
	idlePullRect, ok := tt.Find("Pull")
	if !ok {
		t.Fatalf("expected idle Pull rect, texts=%q", tt.Texts())
	}
	idlePushRect, ok := tt.Find("Push")
	if !ok {
		t.Fatalf("expected idle Push rect, texts=%q", tt.Texts())
	}

	for _, op := range []state.SyncOp{state.SyncOpFetch, state.SyncOpPull, state.SyncOpPush} {
		rs.SyncRunning.Set(true)
		rs.SyncOp.Set(op)
		tt.Frame()

		fetchRect, ok := tt.Find("Fetch")
		if !ok {
			t.Fatalf("expected Fetch rect during %s", op)
		}
		pullRect, ok := tt.Find("Pull")
		if !ok {
			t.Fatalf("expected Pull rect during %s", op)
		}
		pushRect, ok := tt.Find("Push")
		if !ok {
			t.Fatalf("expected Push rect during %s", op)
		}
		if math.Abs(float64(idleFetchRect.X-fetchRect.X)) > 1 || math.Abs(float64(idleFetchRect.W-fetchRect.W)) > 1 ||
			math.Abs(float64(idlePullRect.X-pullRect.X)) > 1 || math.Abs(float64(idlePullRect.W-pullRect.W)) > 1 ||
			math.Abs(float64(idlePushRect.X-pushRect.X)) > 1 || math.Abs(float64(idlePushRect.W-pushRect.W)) > 1 {
			t.Fatalf("sync button layout shifted during %s: idle=(%+v,%+v,%+v) cur=(%+v,%+v,%+v)",
				op, idleFetchRect, idlePullRect, idlePushRect, fetchRect, pullRect, pushRect)
		}

		if err := tt.Click("Fetch"); err != nil {
			t.Fatalf("click disabled Fetch during %s: %v", op, err)
		}
		tt.Frame()
		if got := rs.SyncOp.Peek(); got != op {
			t.Fatalf("expected SyncOp unchanged (%q) when Fetch disabled, got %q", op, got)
		}
		if err := tt.Click("Pull"); err != nil {
			t.Fatalf("click disabled Pull during %s: %v", op, err)
		}
		tt.Frame()
		if got := st.ActiveDialog.Peek(); got != state.DialogNone {
			t.Fatalf("expected Pull disabled during %s, got dialog %q", op, got)
		}
		if err := tt.Click("Push"); err != nil {
			t.Fatalf("click disabled Push during %s: %v", op, err)
		}
		tt.Frame()
		if got := st.ActiveDialog.Peek(); got != state.DialogNone {
			t.Fatalf("expected Push disabled during %s, got dialog %q", op, got)
		}
	}

	rs.SyncRunning.Set(false)
	rs.SyncOp.Set(state.SyncOpNone)
	tt.Frame()

	if err := tt.Click("Fetch"); err != nil {
		t.Fatalf("click enabled Fetch: %v", err)
	}
	tt.Frame()

	if err := tt.Click("Pull"); err != nil {
		t.Fatalf("click enabled Pull: %v", err)
	}
	tt.Frame()
	if got := st.ActiveDialog.Peek(); got != state.DialogPullOptions {
		t.Fatalf("ActiveDialog = %q, want %q after Pull click", got, state.DialogPullOptions)
	}
	st.CloseDialog()

	if err := tt.Click("Push"); err != nil {
		t.Fatalf("click enabled Push: %v", err)
	}
	tt.Frame()
	if got := st.ActiveDialog.Peek(); got != state.DialogPushOptions {
		t.Fatalf("ActiveDialog = %q, want %q after Push click", got, state.DialogPushOptions)
	}

	for _, loc := range tt.Untracked() {
		if !strings.Contains(loc, "github.com/egoist/mygo") {
			t.Errorf("untracked signal read in GitWave code: %s", loc)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
