package workbench

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func runGitTest(t *testing.T, dir string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(),
		"GIT_AUTHOR_NAME=Tester",
		"GIT_AUTHOR_EMAIL=tester@example.com",
		"GIT_COMMITTER_NAME=Tester",
		"GIT_COMMITTER_EMAIL=tester@example.com",
	)
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v failed: %v\n%s", args, err, string(out))
	}
}

func TestWorkbenchEndToEndHeadless(t *testing.T) {
	repoDir := filepath.Join(t.TempDir(), "sample-repo")
	if err := os.MkdirAll(repoDir, 0o755); err != nil {
		t.Fatal(err)
	}
	runGitTest(t, repoDir, "init")
	if err := os.WriteFile(filepath.Join(repoDir, "README.md"), []byte("# Hello\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGitTest(t, repoDir, "add", "README.md")
	runGitTest(t, repoDir, "commit", "-m", "init commit")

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
	ws, err := appCtx.CreateWorkspace(ctx, "Test Workspace")
	if err != nil {
		t.Fatal(err)
	}
	repos, err := appCtx.AddLocalRepos(ctx, ws.ID, []string{repoDir})
	if err != nil || len(repos) == 0 {
		t.Fatalf("add local repo failed: %v", err)
	}

	st := state.NewAppState(appCtx, i18n.NewCatalog("en"), theme.NewStore(theme.StyleNeutral, theme.ModeSystem, "", "", 13, 12))
	tt := ui.NewTester(View(st), 1200, 800)
	t.Cleanup(tt.Close)

	st.LoadWorkspaces(ws.ID)
	deadline := time.Now().Add(15 * time.Second)
	for time.Now().Before(deadline) {
		tt.Frame()
		rs := st.RepoState(repos[0].ID)
		if st.ActiveRepo() != nil && len(rs.Commits.Peek()) > 0 && !rs.Refreshing.Peek() {
			break
		}
		time.Sleep(25 * time.Millisecond)
	}
	if rs := st.RepoState(repos[0].ID); st.ActiveRepo() == nil || len(rs.Commits.Peek()) == 0 || rs.Refreshing.Peek() {
		t.Fatalf("timed out waiting for initial repo refresh (activeRepo=%v, commits=%d, refreshing=%v)",
			st.ActiveRepo() != nil, len(rs.Commits.Peek()), rs.Refreshing.Peek())
	}
	tt.Frame()

	if !tt.HasText("Test Workspace") || !tt.HasText("sample-repo") {
		t.Fatalf("expected workspace and repo labels in workbench, texts=%q", tt.Texts())
	}

	// Legacy default view lands on History
	if st.RepoState(repos[0].ID).ActiveTab.Peek() != state.TabHistory {
		t.Fatal("expected History tab active by default")
	}

	if err := tt.Click("Changes"); err != nil {
		t.Fatalf("switch to Changes tab: %v", err)
	}
	tt.Frame()
	if st.RepoState(repos[0].ID).ActiveTab.Peek() != state.TabChanges {
		t.Fatal("expected Changes tab active after click")
	}

	if err := tt.Click("History"); err != nil {
		t.Fatalf("switch back to History tab: %v", err)
	}
	tt.Frame()
	if st.RepoState(repos[0].ID).ActiveTab.Peek() != state.TabHistory {
		t.Fatal("expected History tab active after switching back")
	}

	// Toggle command palette via Ctrl/Cmd+K shortcut
	tt.Key(ui.Cmd, ui.KeyK)
	tt.Frame()
	if !st.CommandPalette.Peek() {
		t.Fatal("expected Command Palette open after Cmd+K")
	}
	tt.Key(0, ui.KeyEscape)
	tt.Frame()

	for _, loc := range tt.Untracked() {
		if !strings.Contains(loc, "github.com/egoist/mygo") {
			t.Errorf("untracked signal read in GitWave code: %s", loc)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
