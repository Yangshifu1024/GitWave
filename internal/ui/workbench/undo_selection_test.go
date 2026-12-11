package workbench

import (
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func TestUndoConfirmationFollowsSelectedRepository(t *testing.T) {
	db, err := storage.OpenInMemory()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	a, err := app.NewAppContext(app.Options{Settings: storage.NewSQLiteAppSettingsRepo(db), Workspaces: storage.NewSQLiteWorkspaceRepo(db)})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = a.Close() })
	ws, err := a.CreateWorkspace(t.Context(), "test")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	repo, err := a.InitRepo(t.Context(), ws.ID, dir)
	if err != nil {
		t.Fatal(err)
	}
	runGitTest(t, dir, "config", "user.name", "Test")
	runGitTest(t, dir, "config", "user.email", "test@example.invalid")
	if err := os.WriteFile(filepath.Join(dir, "a"), []byte("text"), 0600); err != nil {
		t.Fatal(err)
	}
	runGitTest(t, dir, "add", "a")
	if _, err := a.Commit(t.Context(), ws.ID, repo.ID, "base"); err != nil {
		t.Fatal(err)
	}
	ws.Repos = []domain.RepoRef{repo, {ID: "other", WorkspaceID: ws.ID}}
	st := state.NewAppState(a, nil, nil)
	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(repo.ID)
	posted := make(chan func(), 1)
	st.SetPostFunc(func(fn func()) { posted <- fn })
	preview := func() func() {
		t.Helper()
		openUndo(st, false, nil)
		select {
		case fn := <-posted:
			return fn
		case <-time.After(5 * time.Second):
			t.Fatal("preview did not finish")
			return nil
		}
	}
	apply := preview()
	st.ActiveRepoID.Set("other")
	apply()
	if st.Confirm.Peek() != nil {
		t.Fatal("stale preview opened a dialog in the other repository")
	}
	st.ActiveRepoID.Set(repo.ID)
	preview()()
	confirm := st.Confirm.Peek()
	if confirm == nil {
		t.Fatal("current repository preview missing")
	}
	st.ActiveRepoID.Set("other")
	key := "apply-undo:" + repo.ID
	before := st.NextGeneration(key)
	confirm.OnConfirm()
	if !st.IsCurrentGeneration(key, before) {
		t.Fatal("stale confirmation started undo in the old repository")
	}
}
