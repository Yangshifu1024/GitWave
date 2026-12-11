package history

import (
	"context"
	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/egoist/mygo/ui"
)

func TestModifiedCommitClickOpensOrderedComparison(t *testing.T) {
	st := state.NewAppState(nil, nil, nil)
	ws := &domain.Workspace{ID: "w", Repos: []domain.RepoRef{{ID: "r", WorkspaceID: "w", Path: "/repo", Status: domain.RepoStatusActive}}}
	st.ActiveWorkspace.Set(ws)
	st.ActiveRepoID.Set("r")
	rs := st.RepoState("r")
	commits := []domain.CommitSummary{{SHA: "abcd1234abcd", MessageSummary: "newer"}, {SHA: "cdef3456cdef", MessageSummary: "older"}}
	rs.Commits.Set(commits)
	rs.SelectedCommit.Set(commits[0].SHA)
	tt := ui.NewTester(func() { View(st) }, 1100, 700)
	t.Cleanup(tt.Close)
	tt.HoldModifiers(ui.Ctrl)
	if err := tt.Click("older"); err != nil {
		t.Fatal(err)
	}
	tt.HoldModifiers(0)
	req := rs.Inspection.Peek()
	if req == nil || req.ThreeDot || req.Base != commits[1].SHA || req.Target != commits[0].SHA {
		t.Fatalf("comparison %+v", req)
	}
	if err := tt.Click("Close"); err != nil {
		t.Fatal(err)
	}
	if rs.Inspection.Peek() != nil {
		t.Fatal("closing comparison did not restore commit details")
	}
}

func TestFileHistoryAndComparisonLoadInHeadlessPanel(t *testing.T) {
	dir := t.TempDir()
	git := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v %s", args, err, out)
		}
	}
	git("init", "-b", "main")
	git("config", "user.name", "Tester")
	git("config", "user.email", "test@example.org")
	if err := os.WriteFile(filepath.Join(dir, "readme"), []byte("text\n"), 0644); err != nil {
		t.Fatal(err)
	}
	git("add", ".")
	git("commit", "-m", "first entry")
	if err := os.WriteFile(filepath.Join(dir, "readme"), []byte("text\nchange\n"), 0644); err != nil {
		t.Fatal(err)
	}
	git("commit", "-am", "second entry")
	db, err := storage.OpenAt(filepath.Join(t.TempDir(), "state.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	a, err := app.NewAppContext(app.Options{Workspaces: storage.NewSQLiteWorkspaceRepo(db), Settings: storage.NewSQLiteAppSettingsRepo(db)})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = a.Close() })
	ctx := context.Background()
	ws, err := a.CreateWorkspace(ctx, "Review")
	if err != nil {
		t.Fatal(err)
	}
	ws.Repos, err = a.AddLocalRepos(ctx, ws.ID, []string{dir})
	if err != nil {
		t.Fatal(err)
	}
	st := state.NewAppState(a, nil, nil)
	posted := make(chan func(), 32)
	st.SetPostFunc(func(fn func()) { posted <- fn })
	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(ws.Repos[0].ID)
	rs := st.RepoState(ws.Repos[0].ID)
	rs.OpenFileHistory("readme")
	tt := ui.NewTester(func() { View(st) }, 1100, 700)
	t.Cleanup(tt.Close)
	apply := func() {
		t.Helper()
		select {
		case fn := <-posted:
			fn()
			tt.Frame()
		case <-time.After(10 * time.Second):
			t.Fatal("timed out loading panel")
		}
	}
	apply()
	apply()
	if !tt.HasText("File history") || !strings.Contains(strings.Join(tt.Texts(), " "), "second entry") {
		t.Fatalf("file history: %q", tt.Texts())
	}
	rs.OpenComparison("HEAD~", "HEAD", false)
	tt.Frame()
	apply()
	apply()
	if !tt.HasText("1 files, +1 −0") {
		t.Fatalf("comparison: %q", tt.Texts())
	}
	if reads := tt.Untracked(); len(reads) > 0 {
		t.Errorf("untracked reads: %v", reads)
	}
	if writes := tt.OwnedWrites(); len(writes) > 0 {
		t.Errorf("owned writes: %v", writes)
	}
}
