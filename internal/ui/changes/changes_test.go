package changes

import (
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func TestConflictParserAndResolutionChoices(t *testing.T) {
	raw := "line 1\n<<<<<<< HEAD\nours line\n=======\ntheirs line\n>>>>>>> feature\nline end\n"
	blocks := ParseConflictBlocks(raw)
	if len(blocks) != 1 {
		t.Fatalf("expected 1 conflict block, got %d", len(blocks))
	}
	if blocks[0].Ours != "ours line" || blocks[0].Theirs != "theirs line" {
		t.Fatalf("unexpected conflict sides: %+v", blocks[0])
	}

	if got := ResolveBlockInContent(raw, 0, ResolveOurs); got != "line 1\nours line\nline end\n" {
		t.Fatalf("ResolveOurs = %q", got)
	}
	if got := ResolveBlockInContent(raw, 0, ResolveTheirs); got != "line 1\ntheirs line\nline end\n" {
		t.Fatalf("ResolveTheirs = %q", got)
	}
	if got := ResolveBlockInContent(raw, 0, ResolveBoth); got != "line 1\nours line\ntheirs line\nline end\n" {
		t.Fatalf("ResolveBoth = %q", got)
	}
}

func TestChangesViewHeadlessRenderAndDiffToggle(t *testing.T) {
	st := state.NewAppState(nil, nil, nil)
	ws := &domain.Workspace{
		ID:   "ws-1",
		Name: "Default",
		Repos: []domain.RepoRef{
			{ID: "repo-1", WorkspaceID: "ws-1", Path: "/tmp/repo", Status: domain.RepoStatusActive},
		},
	}
	st.ActiveWorkspace.Set(ws)
	st.ActiveRepoID.Set("repo-1")

	rs := st.RepoState("repo-1")
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: "repo-1",
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "hello.go", Kind: domain.FileStatusKindModified, Staged: false},
			{Path: "staged.go", Kind: domain.FileStatusKindAdded, Staged: true},
		},
	})
	rs.SelectedFile.Set("hello.go")
	rs.DiffPreview.Set(&gitcli.DiffPreview{
		Diff: gitcli.DiffSummary{
			Files: []domain.FileDiff{
				{
					Path: "hello.go",
					Hunks: []domain.DiffHunk{
						{
							OldStart: 1, OldLines: 1, NewStart: 1, NewLines: 2,
							Lines: []domain.DiffLine{
								{Kind: domain.DiffLineContext, Content: "package main"},
								{Kind: domain.DiffLineAdded, Content: "var x = 1"},
							},
						},
					},
				},
			},
		},
	})

	tt := ui.NewTester(func() {
		View(st, nil)
	}, 960, 640)
	t.Cleanup(tt.Close)

	if !tt.HasText("hello.go") || !tt.HasText("staged.go") {
		t.Fatalf("expected file rows in changes view, texts=%q", tt.Texts())
	}
	if !tt.HasText("Type") || !tt.HasText("Amend") || !tt.HasText("Generate") || !tt.HasText("Commit 1 file") {
		t.Fatalf("expected unified composer controls in changes view, texts=%q", tt.Texts())
	}
	if _, ok := tt.Find("Toggle navigator"); ok {
		t.Fatal("unexpected Toggle navigator button in changes toolbar")
	}
	if _, ok := tt.Find("Focus diff"); ok {
		t.Fatal("unexpected Focus diff button in changes toolbar")
	}

	rs.CommitMessage.Set("feat: add unified composer")
	tt.Frame()
	if !tt.HasText("26 chars") {
		t.Fatalf("expected composer char counter, texts=%q", tt.Texts())
	}

	// Use a deterministic 80-char ASCII subject to trigger the >72 first-line hint.
	rs.CommitMessage.Set("feat: this subject line is deliberately written to exceed seventy-two characters cleanly")
	tt.Frame()
	if !tt.HasText("first line > 72") {
		t.Fatalf("expected composer >72 first line hint, texts=%q", tt.Texts())
	}

	st.Locale.SetLocale("zh-CN")
	tt.Frame()
	if !tt.HasText("类型") || !tt.HasText("修正") || !tt.HasText("生成") || !tt.HasText("提交 1 个文件") {
		t.Fatalf("expected zh-CN unified composer labels, texts=%q", tt.Texts())
	}
	st.Locale.SetLocale("en")
	tt.Frame()
	if err := tt.Click("Side by side"); err != nil {
		t.Fatalf("click Side by side: %v", err)
	}
	if !rs.SplitDiff.Peek() {
		t.Fatal("expected SplitDiff true after clicking Side by side")
	}

	rs.InlineExplanation.Set("Explained change.")
	tt.Frame()
	if !tt.HasText("AI explanation") || !tt.HasText("Explained change.") {
		t.Fatalf("expected inline AI explanation card, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestSelectPatchLinesAndPrefixReplacement(t *testing.T) {
	if got := ReplaceCommitPrefix("update button", "feat"); got != "feat: update button" {
		t.Fatalf("ReplaceCommitPrefix = %q", got)
	}
	if got := ReplaceCommitPrefix("feat: update button\n\nbody", "fix"); got != "fix: update button\n\nbody" {
		t.Fatalf("ReplaceCommitPrefix preserve body = %q", got)
	}

	prev := &patch.Preview{
		Token: "tok",
		Hunks: [][]string{
			{"@@ -1,2 +1,3 @@", " line1", "-old", "+new1", "+new2"},
		},
	}
	hunk, lines, ok := SelectPatchLines(prev, false, editor.DiffNew, 1, 2)
	if !ok || hunk != 0 || len(lines) != 2 || lines[0] != 3 || lines[1] != 4 {
		t.Fatalf("SelectPatchLines unstaged = (%d, %v, %v)", hunk, lines, ok)
	}
	// Staged reverse selection on DiffOld corresponds to index 3/4 ('+') in HEAD-to-index reverse view.
	hunk2, lines2, ok2 := SelectPatchLines(prev, true, editor.DiffOld, 1, 1)
	if !ok2 || hunk2 != 0 || len(lines2) != 1 || lines2[0] != 3 {
		t.Fatalf("SelectPatchLines staged reverse = (%d, %v, %v)", hunk2, lines2, ok2)
	}
}

func TestDiffPaneLiquidGlassIdleAndScrollPersistence(t *testing.T) {
	st := state.NewAppState(nil, nil, nil)
	st.Theme.Style.Set(theme.StyleLiquidGlass)
	ws := &domain.Workspace{
		ID:   "ws-1",
		Name: "Default",
		Repos: []domain.RepoRef{
			{ID: "repo-1", WorkspaceID: "ws-1", Path: "/tmp/repo", Status: domain.RepoStatusActive},
		},
	}
	st.ActiveWorkspace.Set(ws)
	st.ActiveRepoID.Set("repo-1")

	longSegment := strings.Repeat("x", 220)
	hunk1Lines := make([]domain.DiffLine, 0, 24)
	for i := range 24 {
		kind := domain.DiffLineContext
		if i%5 == 0 {
			kind = domain.DiffLineAdded
		}
		hunk1Lines = append(hunk1Lines, domain.DiffLine{
			Kind:    kind,
			Content: fmt.Sprintf("var line_%02d = %q // %02d", i+1, longSegment, i+1),
		})
	}
	hunk2Lines := make([]domain.DiffLine, 0, 24)
	for i := range 24 {
		kind := domain.DiffLineContext
		switch i % 4 {
		case 0:
			kind = domain.DiffLineRemoved
		case 1:
			kind = domain.DiffLineAdded
		}
		hunk2Lines = append(hunk2Lines, domain.DiffLine{
			Kind:    kind,
			Content: fmt.Sprintf("func second_%02d() string { return %q }", i+25, longSegment),
		})
	}

	rs := st.RepoState("repo-1")
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: "repo-1",
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "long_diff.go", Kind: domain.FileStatusKindModified, Staged: false},
		},
	})
	rs.SelectedFile.Set("long_diff.go")
	rs.DiffPreview.Set(&gitcli.DiffPreview{
		Diff: gitcli.DiffSummary{
			Files: []domain.FileDiff{
				{
					Path: "long_diff.go",
					Hunks: []domain.DiffHunk{
						{OldStart: 1, OldLines: 20, NewStart: 1, NewLines: 24, Lines: hunk1Lines},
						{OldStart: 40, OldLines: 20, NewStart: 44, NewLines: 24, Lines: hunk2Lines},
					},
				},
			},
		},
	})

	tt := ui.NewTester(func() {
		View(st, nil)
	}, 1000, 700)
	t.Cleanup(tt.Close)

	for range 5 {
		tt.Frame()
	}
	tt.Advance(200 * time.Millisecond)

	if tt.FrameRequested() || tt.Animating() || tt.Timers() != 0 {
		t.Fatalf("expected idle DiffPane under StyleLiquidGlass, got FrameRequested=%v Animating=%v Timers=%d",
			tt.FrameRequested(), tt.Animating(), tt.Timers())
	}

	diffPt := ui.Point{X: 650, Y: 320}
	tt.Scroll(diffPt, 120, 180)
	for range 3 {
		tt.Frame()
	}
	tt.Scroll(diffPt, 80, 140)
	for range 3 {
		tt.Frame()
	}
	tt.Advance(200 * time.Millisecond)

	if tt.FrameRequested() || tt.Animating() || tt.Timers() != 0 {
		t.Fatalf("expected settled DiffPane after horizontal/vertical scroll, got FrameRequested=%v Animating=%v Timers=%d",
			tt.FrameRequested(), tt.Animating(), tt.Timers())
	}

	for _, u := range tt.Untracked() {
		if !strings.Contains(u, "github.com/egoist/mygo") {
			t.Errorf("unexpected untracked signal read: %s", u)
		}
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
