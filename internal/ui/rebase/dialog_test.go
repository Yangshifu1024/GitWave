package rebase

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func TestRebaseDialogRenderAndReorder(t *testing.T) {
	st := state.NewAppState(nil, nil, nil)
	orig := []gitcli.InteractiveRebaseTodo{
		{Action: gitcli.IRebasePick, SHA: "1111111aaaaaaa", Summary: "feat: first"},
		{Action: gitcli.IRebasePick, SHA: "2222222bbbbbbb", Summary: "fix: second"},
		{Action: gitcli.IRebasePick, SHA: "3333333ccccccc", Summary: "fixup! feat: first"},
	}
	items := ui.NewSignalFunc(orig, nil)
	autosquash := ui.NewSignal(false)
	st.RebasePlan.Set(&state.RebaseSession{
		WorkspaceID: "ws",
		RepoID:      "repo",
		UpstreamSHA: "0000000rootsha",
		Autosquash:  autosquash,
		OrigItems:   orig,
		Items:       items,
		Running:     ui.NewSignal(false),
		HasPushed:   true,
		DirtyCount:  2,
	})
	st.OpenDialog(state.DialogInteractiveRebase)

	tt := ui.NewTester(func() {
		ui.Box().Children(func() {
			Dialog(st)
		})
	}, 760, 640)
	t.Cleanup(tt.Close)

	if !tt.HasText("feat: first") || !tt.HasText("fix: second") {
		t.Fatalf("missing commit rows, texts=%q", tt.Texts())
	}
	if !tt.HasText("2 uncommitted files") || !tt.HasText("already pushed") {
		t.Fatalf("expected dirty blocker & pushed warning, texts=%q", tt.Texts())
	}

	// Toggle --autosquash and verify fixup! row moves directly below feat: first
	if err := tt.Click("Autosquash fixup and squash commits"); err != nil {
		t.Fatalf("click autosquash: %v", err)
	}
	tt.Frame()
	sq := items.Peek()
	if len(sq) != 3 || sq[1].SHA != "3333333ccccccc" || sq[1].Action != gitcli.IRebaseFixup {
		t.Fatalf("autosquash did not reorder fixup! entry: %+v", sq)
	}

	MoveRow(items, "2222222bbbbbbb", -1)
	tt.Frame()
	cur := items.Peek()
	if cur[0].SHA != "2222222bbbbbbb" && cur[1].SHA != "2222222bbbbbbb" {
		t.Fatalf("expected MoveRow to reorder, got %+v", cur)
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
