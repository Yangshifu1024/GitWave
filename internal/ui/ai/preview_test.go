package ai

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/infra/ai"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func TestAIPreviewDialogShowsScrubbedTextBeforeSend(t *testing.T) {
	st := state.NewAppState(nil, nil, nil)
	sess := &state.AIPreviewSession{
		Payload: app.AIPreviewPayload{
			PreviewID:         42,
			Kind:              "commit",
			System:            "sys",
			User:              "Diff without secret [REDACTED]",
			Counts:            ai.RedactionCounts{SecretLines: 1, Emails: 2},
			PrivateKeyWarning: true,
		},
		Workspace:  "ws-1",
		Repo:       "repo-1",
		UserDraft:  ui.NewSignal("Diff without secret [REDACTED]"),
		Response:   ui.NewSignal(""),
		Streaming:  ui.NewSignal(false),
		Done:       ui.NewSignal(false),
		SendError:  ui.NewSignal(""),
		ApplyTitle: "Apply",
	}
	st.AIPreview.Set(sess)
	st.OpenDialog(state.DialogAIPreview)

	tt := ui.NewTester(func() {
		ui.Box().Children(func() {
			PreviewDialog(st)
		})
	}, 800, 680)
	t.Cleanup(tt.Close)

	if !tt.HasText("Redacted: 3") {
		t.Fatalf("expected redaction count badge, texts=%q", tt.Texts())
	}
	if !tt.HasText("Private key detected") {
		t.Fatalf("expected private key warning, texts=%q", tt.Texts())
	}
	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
