package state

import (
	"context"
	"fmt"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/storage"
)

func TestLocateDeepHistoryRestoresGraphAndIgnoresSupersededSelection(t *testing.T) {
	repoDir := t.TempDir()
	run := func(args ...string) string {
		cmd := exec.Command("git", args...)
		cmd.Dir = repoDir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v: %s", args, err, out)
		}
		return strings.TrimSpace(string(out))
	}
	run("init", "-q", "-b", "main")
	var history strings.Builder
	for i := 0; i < 5500; i++ {
		fmt.Fprintf(&history, "commit refs/heads/main\ncommitter Test <t@example.com> %d +0000\ndata 1\nx\n\n", 1000000000+i)
	}
	cmd := exec.Command("git", "fast-import", "--quiet")
	cmd.Dir = repoDir
	cmd.Stdin = strings.NewReader(history.String())
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("fast-import: %v: %s", err, out)
	}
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
	ws, err := appCtx.CreateWorkspace(ctx, "Test WS")
	if err != nil {
		t.Fatal(err)
	}
	repos, err := appCtx.AddLocalRepos(ctx, ws.ID, []string{repoDir})
	if err != nil || len(repos) == 0 {
		t.Fatalf("AddLocalRepos failed: %v", err)
	}
	ws.Repos = repos

	st := NewAppState(appCtx, nil, nil)
	postCh := make(chan func(), 64)
	doneCh := make(chan struct{})
	defer close(doneCh)
	st.SetPostFunc(func(fn func()) {
		select {
		case postCh <- fn:
		case <-doneCh:
		}
	})

	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(repos[0].ID)
	rs := st.RepoState(repos[0].ID)
	pump := func(next func() bool) {
		deadline := time.After(15 * time.Second)
		for !next() {
			select {
			case fn := <-postCh:
				fn()
			case <-deadline:
				t.Fatal("timed out")
			}
		}
	}
	st.LoadHistoryInitial(ws.ID, repos[0].ID)
	pump(func() bool { return len(rs.Commits.Peek()) == 250 })
	head := rs.Commits.Peek()[0].SHA
	defer func() { rs.graphSession.Close(); rs.searchSession.Close() }()
	for _, distance := range []string{"HEAD~2750", "HEAD~4999"} {
		sha := run("rev-parse", distance)
		st.LocateCommit(ws.ID, rs.RepoID, sha)
		pump(func() bool { return rs.HistoryStart.Peek() == sha })
		if rs.Commits.Index(sha) != 0 || rs.SelectedCommit.Peek() != sha || len(rs.Commits.Peek()) != 250 {
			t.Fatalf("unexpected target window at %s", distance)
		}
		st.LoadHistoryMore(ws.ID, rs.RepoID)
		pump(func() bool { return len(rs.Commits.Peek()) == 500 })
		if got := rs.Commits.Peek()[250].SHA; got != run("rev-parse", sha+"~250") {
			t.Fatalf("wrong continuation: %s", got)
		}
		st.RestoreHistory(ws.ID, rs.RepoID)
		if rs.HistoryStart.Peek() != "" || rs.Commits.Peek()[0].SHA != head || len(rs.Commits.Peek()) != 250 || rs.SelectedCommit.Peek() != head {
			t.Fatal("main graph was not restored")
		}
	}
	st.LocateCommit(ws.ID, rs.RepoID, run("rev-parse", "HEAD~3000"))
	st.SelectCommit(ws.ID, rs.RepoID, head)
	pump(func() bool { return rs.CommitDetails.Peek() != nil && rs.CommitDetails.Peek().SHA == head })
	if rs.pendingLocate != nil || rs.HistoryStart.Peek() != "" {
		t.Fatal("superseded locate changed the graph")
	}
}
