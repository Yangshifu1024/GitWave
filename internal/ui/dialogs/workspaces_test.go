package dialogs

import (
	"context"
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

func TestWorkspaceDialogsEnterSubmitAndEscapeHeadless(t *testing.T) {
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

	st := state.NewAppState(appCtx, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	tt := ui.NewTester(func() {
		st.SetPostFunc(ui.Current().Post)
		ui.Box().Children(func() {
			WorkspaceDialogs(st)
		})
	}, 640, 480)
	t.Cleanup(tt.Close)

	// 1. Open Create Workspace dialog; pressing Enter with empty input keeps dialog open and creates nothing.
	st.OpenDialog(state.DialogCreateWorkspace)
	tt.Frame()
	if active, _ := tt.TextInputActive(); !active {
		t.Fatal("expected Create Workspace TextInput to auto-focus on open")
	}
	tt.Key(0, ui.KeyEnter)
	tt.Frame()
	if st.ActiveDialog.Peek() != state.DialogCreateWorkspace {
		t.Fatalf("expected Create Workspace dialog to remain open on empty Enter, got %q", st.ActiveDialog.Peek())
	}

	// 2. Type workspace name and press Enter -> creates workspace and closes dialog.
	tt.Type("My Workspace")
	tt.Frame()
	tt.Key(0, ui.KeyEnter)
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		tt.Frame()
		if st.ActiveDialog.Peek() == state.DialogNone && len(st.Workspaces.Peek()) > 0 {
			break
		}
		time.Sleep(20 * time.Millisecond)
	}
	if st.ActiveDialog.Peek() != state.DialogNone {
		t.Fatalf("expected Create Workspace dialog to close after Enter submit, got %q", st.ActiveDialog.Peek())
	}
	list, err := appCtx.ListWorkspaces(context.Background())
	if err != nil {
		t.Fatalf("ListWorkspaces: %v", err)
	}
	if len(list) != 1 || list[0].Name != "My Workspace" {
		t.Fatalf("expected workspace %q in SQLite, got %+v", "My Workspace", list)
	}

	// 3. Reopen Create Workspace and press Escape -> closes cleanly.
	st.OpenDialog(state.DialogCreateWorkspace)
	tt.Frame()
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if st.ActiveDialog.Peek() != state.DialogNone {
		t.Fatalf("expected Create Workspace dialog to close on Escape, got %q", st.ActiveDialog.Peek())
	}

	// 4. Open Rename Workspace, replace name via Ctrl/Cmd+A + typing + Enter -> renames in SQLite and closes.
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		tt.Frame()
		if st.ActiveWorkspace.Peek() != nil {
			break
		}
		time.Sleep(20 * time.Millisecond)
	}
	if st.ActiveWorkspace.Peek() == nil {
		t.Fatal("expected created workspace to become ActiveWorkspace")
	}

	st.OpenDialog(state.DialogRenameWorkspace)
	tt.Frame()
	if active, _ := tt.TextInputActive(); !active {
		t.Fatal("expected Rename Workspace TextInput to auto-focus on open")
	}
	tt.Key(ui.Cmd, ui.KeyA)
	tt.Type("Renamed Workspace")
	tt.Frame()
	tt.Key(0, ui.KeyEnter)
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		tt.Frame()
		if st.ActiveDialog.Peek() == state.DialogNone {
			if ws := st.ActiveWorkspace.Peek(); ws != nil && ws.Name == "Renamed Workspace" {
				break
			}
		}
		time.Sleep(20 * time.Millisecond)
	}
	if st.ActiveDialog.Peek() != state.DialogNone {
		t.Fatalf("expected Rename Workspace dialog to close after Enter submit, got %q", st.ActiveDialog.Peek())
	}
	list, err = appCtx.ListWorkspaces(context.Background())
	if err != nil {
		t.Fatalf("ListWorkspaces after rename: %v", err)
	}
	if len(list) != 1 || list[0].Name != "Renamed Workspace" {
		t.Fatalf("expected workspace %q after rename, got %+v", "Renamed Workspace", list)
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
