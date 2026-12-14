package changes

import (
	"bytes"
	"context"
	"encoding/base64"
	"fmt"
	"image"
	"image/color"
	"image/png"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
	"github.com/Yangshifu1024/GitWave/internal/storage"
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

func TestChangesToolbarFlattenedActionsAndDiscardAll(t *testing.T) {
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
	rs.SelectedFileStaged.Set(false)

	tt := ui.NewTester(func() {
		View(st, nil)
	}, 1100, 640)
	t.Cleanup(tt.Close)

	// Old "More" menu button must be removed and flattened actions rendered.
	if _, ok := tt.Find("More"); ok {
		t.Fatal("unexpected legacy More button in changes toolbar")
	}
	for _, label := range []string{"Discard All", "Stage", "Unstage", "Discard changes…", "Edit .gitignore…"} {
		if !tt.HasText(label) {
			t.Fatalf("expected flattened toolbar button %q, texts=%q", label, tt.Texts())
		}
	}
	if tt.HasText("Abort merge…") || tt.HasText("Continue rebase") {
		t.Fatalf("unexpected merge/rebase buttons in normal repo state, texts=%q", tt.Texts())
	}

	// Verify zh-CN labels and absence of "更多".
	st.Locale.SetLocale("zh-CN")
	tt.Frame()
	if _, ok := tt.Find("更多"); ok {
		t.Fatal("unexpected legacy 更多 button in zh-CN changes toolbar")
	}
	for _, label := range []string{"丢弃全部", "暂存", "取消暂存", "丢弃变更…", "编辑 .gitignore…"} {
		if !tt.HasText(label) {
			t.Fatalf("expected zh-CN flattened toolbar button %q, texts=%q", label, tt.Texts())
		}
	}
	st.Locale.SetLocale("en")
	tt.Frame()

	// Edit .gitignore… opens DialogIgnoreRules.
	if err := tt.Click("Edit .gitignore…"); err != nil {
		t.Fatalf("click Edit .gitignore…: %v", err)
	}
	if got := st.ActiveDialog.Peek(); got != state.DialogIgnoreRules {
		t.Fatalf("ActiveDialog = %q, want %q", got, state.DialogIgnoreRules)
	}
	st.CloseDialog()
	tt.Frame()

	// Conditional Merge / Rebase actions appear only in matching repo states.
	rs.RepoOpState.Set(app.RepoStateMerging)
	tt.Frame()
	if !tt.HasText("Abort merge…") {
		t.Fatalf("expected Abort merge… button in merging state, texts=%q", tt.Texts())
	}
	if tt.HasText("Continue rebase") {
		t.Fatal("unexpected Continue rebase button in merging state")
	}
	if err := tt.Click("Abort merge…"); err != nil {
		t.Fatalf("click Abort merge…: %v", err)
	}
	if got := st.ActiveDialog.Peek(); got != state.DialogConfirm {
		t.Fatalf("ActiveDialog after Abort merge… = %q, want %q", got, state.DialogConfirm)
	}
	if req := st.Confirm.Peek(); req == nil || !req.Destructive || req.Title != "Abort merge" {
		t.Fatalf("unexpected Abort merge confirm request: %+v", req)
	}
	st.Confirm.Set(nil)
	st.CloseDialog()

	rs.RepoOpState.Set(app.RepoStateRebasing)
	tt.Frame()
	if !tt.HasText("Continue rebase") {
		t.Fatalf("expected Continue rebase button in rebasing state, texts=%q", tt.Texts())
	}
	if tt.HasText("Abort merge…") {
		t.Fatal("unexpected Abort merge… button in rebasing state")
	}
	rs.RepoOpState.Set(app.RepoStateClean)
	tt.Frame()

	resetConfirm := func() {
		st.Confirm.Set(nil)
		st.CloseDialog()
		tt.Frame()
	}

	// Case 1: Discard All with single tracked unstaged file.
	if err := tt.Click("Discard All"); err != nil {
		t.Fatalf("click Discard All (single tracked): %v", err)
	}
	req := st.Confirm.Peek()
	if st.ActiveDialog.Peek() != state.DialogConfirm || req == nil {
		t.Fatal("expected confirm dialog for single tracked Discard All")
	}
	if !req.Destructive || req.ConfirmText != "Discard" ||
		!strings.Contains(req.Title, "hello.go") ||
		!strings.Contains(req.Message, "restored to the last staged version") {
		t.Fatalf("unexpected single tracked confirm: %+v", req)
	}
	resetConfirm()

	// Case 2: Discard All with single untracked file.
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: "repo-1",
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "new.txt", Kind: domain.FileStatusKindUntracked, Staged: false},
			{Path: "staged.go", Kind: domain.FileStatusKindAdded, Staged: true},
		},
	})
	rs.SelectedFile.Set("new.txt")
	rs.SelectedFileStaged.Set(false)
	tt.Frame()
	if err := tt.Click("Discard All"); err != nil {
		t.Fatalf("click Discard All (single untracked): %v", err)
	}
	req = st.Confirm.Peek()
	if req == nil || !req.Destructive || req.ConfirmText != "Delete file" ||
		!strings.Contains(req.Title, "new.txt") ||
		!strings.Contains(req.Message, "deletes the file from disk permanently") {
		t.Fatalf("unexpected single untracked confirm: %+v", req)
	}
	resetConfirm()

	// Single-file Discard changes… on untracked file uses the same untracked wording.
	if err := tt.Click("Discard changes…"); err != nil {
		t.Fatalf("click Discard changes… (untracked): %v", err)
	}
	req = st.Confirm.Peek()
	if req == nil || !req.Destructive || req.ConfirmText != "Delete file" || !strings.Contains(req.Title, "new.txt") {
		t.Fatalf("unexpected single-file untracked confirm: %+v", req)
	}
	resetConfirm()

	// Case 3: Discard All with multiple tracked unstaged files excludes staged & renamed files.
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: "repo-1",
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "a.go", Kind: domain.FileStatusKindModified, Staged: false},
			{Path: "b.go", Kind: domain.FileStatusKindDeleted, Staged: false},
			{Path: "renamed.go", Kind: domain.FileStatusKindRenamed, Staged: false},
			{Path: "staged.go", Kind: domain.FileStatusKindModified, Staged: true},
		},
	})
	rs.SelectedFile.Set("renamed.go")
	rs.SelectedFileStaged.Set(false)
	tt.Frame()

	// Single-file Discard changes… is disabled for renamed files.
	_ = tt.Click("Discard changes…")
	if st.ActiveDialog.Peek() == state.DialogConfirm {
		t.Fatal("expected Discard changes… to stay disabled for renamed file")
	}

	if err := tt.Click("Discard All"); err != nil {
		t.Fatalf("click Discard All (multi tracked): %v", err)
	}
	req = st.Confirm.Peek()
	if req == nil || !req.Destructive || req.ConfirmText != "Discard 2 files" ||
		req.Title != "Discard changes in 2 files?" ||
		!strings.Contains(req.Message, "Uncommitted changes in 2 files will be restored") {
		t.Fatalf("unexpected multi tracked confirm: %+v", req)
	}
	resetConfirm()

	// Case 4: Discard All with multiple unstaged files including untracked.
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: "repo-1",
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "a.go", Kind: domain.FileStatusKindModified, Staged: false},
			{Path: "scratch.tmp", Kind: domain.FileStatusKindUntracked, Staged: false},
		},
	})
	tt.Frame()
	if err := tt.Click("Discard All"); err != nil {
		t.Fatalf("click Discard All (multi mixed): %v", err)
	}
	req = st.Confirm.Peek()
	if req == nil || !req.Destructive || req.ConfirmText != "Discard 2 files" ||
		req.Title != "Discard changes in 2 files?" ||
		!strings.Contains(req.Message, "untracked files are deleted from disk permanently") {
		t.Fatalf("unexpected multi mixed confirm: %+v", req)
	}
	resetConfirm()

	// Disabled state when only staged and renamed files remain.
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: "repo-1",
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "staged.go", Kind: domain.FileStatusKindModified, Staged: true},
			{Path: "renamed.go", Kind: domain.FileStatusKindRenamed, Staged: false},
		},
	})
	rs.SelectedFile.Set("staged.go")
	rs.SelectedFileStaged.Set(true)
	tt.Frame()
	_ = tt.Click("Discard All")
	if st.ActiveDialog.Peek() == state.DialogConfirm {
		t.Fatal("expected Discard All to stay disabled when only staged/renamed files exist")
	}
	_ = tt.Click("Discard changes…")
	if st.ActiveDialog.Peek() == state.DialogConfirm {
		t.Fatal("expected Discard changes… to stay disabled when selected file is staged")
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestDiscardHelpersAndDefensiveFiltering(t *testing.T) {
	files := []domain.FileChange{
		{Path: "both.go", Kind: domain.FileStatusKindModified, Staged: true},
		{Path: "both.go", Kind: domain.FileStatusKindModified, Staged: false},
		{Path: "deleted.go", Kind: domain.FileStatusKindDeleted, Staged: false},
		{Path: "new.txt", Kind: domain.FileStatusKindUntracked, Staged: false},
		{Path: "renamed.go", Kind: domain.FileStatusKindRenamed, Staged: false},
		{Path: "staged_only.go", Kind: domain.FileStatusKindAdded, Staged: true},
	}

	if !hasDiscardableUnstagedFiles(files) {
		t.Fatal("expected hasDiscardableUnstagedFiles to be true")
	}
	got := discardableUnstagedFiles(files)
	if len(got) != 3 || got[0].Path != "both.go" || got[1].Path != "deleted.go" || got[2].Path != "new.txt" {
		t.Fatalf("unexpected discardableUnstagedFiles = %+v", got)
	}

	if f, ok := findFileChange(files, "both.go", true); !ok || !f.Staged {
		t.Fatalf("expected staged match for both.go, got (%+v, %v)", f, ok)
	}
	if f, ok := findFileChange(files, "both.go", false); !ok || f.Staged {
		t.Fatalf("expected unstaged match for both.go, got (%+v, %v)", f, ok)
	}
	if _, ok := findFileChange(files, "", false); ok {
		t.Fatal("expected empty path lookup to fail")
	}

	if hasDiscardableUnstagedFiles([]domain.FileChange{
		{Path: "staged.go", Kind: domain.FileStatusKindModified, Staged: true},
		{Path: "renamed.go", Kind: domain.FileStatusKindRenamed, Staged: false},
	}) {
		t.Fatal("expected hasDiscardableUnstagedFiles false for staged/renamed only")
	}

	// Defensive filtering in confirmDiscardFiles ignores staged and renamed entries.
	st := state.NewAppState(nil, nil, nil)
	st.ActiveWorkspace.Set(&domain.Workspace{ID: "ws-1", Name: "Default"})
	rs := st.RepoState("repo-1")
	confirmDiscardFiles(st, rs, []domain.FileChange{
		{Path: "staged.go", Kind: domain.FileStatusKindModified, Staged: true},
		{Path: "renamed.go", Kind: domain.FileStatusKindRenamed, Staged: false},
	})
	if st.ActiveDialog.Peek() == state.DialogConfirm || st.Confirm.Peek() != nil {
		t.Fatal("expected confirmDiscardFiles to ignore non-discardable files")
	}
}

func TestConflictSaveRequiresSuccessfulReadOfSelectedPath(t *testing.T) {
	for _, tc := range []struct {
		selected, loaded string
		blocks           int
		want             bool
	}{
		{"missing.txt", "", 0, false}, {"next.txt", "last.txt", 0, false}, {"same.txt", "same.txt", 1, false}, {"empty.txt", "empty.txt", 0, true},
	} {
		if got := conflictReady(tc.selected, tc.loaded, tc.blocks); got != tc.want {
			t.Errorf("conflictReady(%q,%q,%d)=%v", tc.selected, tc.loaded, tc.blocks, got)
		}
	}
}

func TestChangesViewWebPImageDiffHeadless(t *testing.T) {
	mustB64 := func(s string) []byte {
		t.Helper()
		b, err := base64.StdEncoding.DecodeString(s)
		if err != nil {
			t.Fatalf("decode base64: %v", err)
		}
		return b
	}
	headWebP := mustB64("UklGRjwAAABXRUJQVlA4IDAAAADQAQCdASoEAAMAAUAmJaACdLoB+AADsAD+8ut//NgVzXPv9//S4P0uD9Lg/9KQAAA=")
	stagedWebP := mustB64("UklGRhwAAABXRUJQVlA4TA8AAAAvBcAAEAfQ/4gCBiKi/wEA")
	workdirWebP := mustB64("UklGRoQAAABXRUJQVlA4WAoAAAACAAAABwAABQAAQU5JTQYAAAAAAAAAAABBTk1GKAAAAAAAAAAAAAcAAAUAAGQAAAJWUDhMDwAAAC8HQAEABxD9j/4HIqL/AQBBTk1GKAAAAAAAAAAAAAcAAAUAAGQAAABWUDhMDwAAAC8HQAEABxDR//4HIqL/AQA=")

	dir := t.TempDir()
	git := func(args ...string) {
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
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	git("init", "-b", "main")
	if err := os.WriteFile(filepath.Join(dir, "logo.webp"), headWebP, 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "logo.webp")
	git("commit", "-m", "feat: add logo.webp")
	if err := os.WriteFile(filepath.Join(dir, "logo.webp"), stagedWebP, 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "logo.webp")
	if err := os.WriteFile(filepath.Join(dir, "logo.webp"), workdirWebP, 0o644); err != nil {
		t.Fatal(err)
	}

	db, err := storage.OpenAt(filepath.Join(t.TempDir(), "state.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	a, err := app.NewAppContext(app.Options{
		Workspaces: storage.NewSQLiteWorkspaceRepo(db),
		Settings:   storage.NewSQLiteAppSettingsRepo(db),
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = a.Close() })

	ctx := context.Background()
	ws, err := a.CreateWorkspace(ctx, "WebP")
	if err != nil {
		t.Fatal(err)
	}
	ws.Repos, err = a.AddLocalRepos(ctx, ws.ID, []string{dir})
	if err != nil || len(ws.Repos) == 0 {
		t.Fatalf("AddLocalRepos failed: %v", err)
	}
	repoID := ws.Repos[0].ID

	st := state.NewAppState(a, nil, nil)
	posted := make(chan func(), 32)
	doneCh := make(chan struct{})
	defer close(doneCh)
	st.SetPostFunc(func(fn func()) {
		select {
		case posted <- fn:
		case <-doneCh:
		}
	})
	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(repoID)

	rs := st.RepoState(repoID)
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: repoID,
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "logo.webp", Kind: domain.FileStatusKindModified, Staged: false},
			{Path: "logo.webp", Kind: domain.FileStatusKindModified, Staged: true},
		},
	})
	rs.SelectedFile.Set("logo.webp")
	rs.SelectedFileStaged.Set(false)

	tt := ui.NewTester(func() { View(st, nil) }, 1000, 640)
	t.Cleanup(tt.Close)

	waitForText := func(want string) {
		t.Helper()
		deadline := time.After(10 * time.Second)
		for !tt.HasText(want) {
			select {
			case fn := <-posted:
				fn()
				tt.Frame()
			case <-deadline:
				t.Fatalf("timed out waiting for %q; texts=%q", want, tt.Texts())
			}
		}
	}

	// Unstaged: :0 (6x4) vs WORKDIR (8x6 animated)
	waitForText("6x4 → 8x6")
	if tt.HasText("Unable to display this image") {
		t.Fatalf("unexpected decode error in unstaged WebP diff, texts=%q", tt.Texts())
	}

	// Switch to Swipe mode, modify workdir file on disk and refresh DiffPreview metadata ->
	// image reloads to 6x4 → 4x3 while preserving Swipe mode (slider 50%).
	if err := tt.Click("Swipe"); err != nil {
		t.Fatalf("switch to Swipe failed: %v", err)
	}
	if err := os.WriteFile(filepath.Join(dir, "logo.webp"), headWebP, 0o644); err != nil {
		t.Fatal(err)
	}
	rs.DiffPreview.Set(&gitcli.DiffPreview{
		SelectedWorktreeModTime: time.Now().Add(time.Second),
		SelectedWorktreeSize:    int64(len(headWebP)),
	})
	tt.Frame()
	waitForText("6x4 → 4x3")
	if !tt.HasText("50%") {
		t.Fatalf("expected Swipe mode preserved across worktree edit, texts=%q", tt.Texts())
	}
	if err := tt.Click("Side by Side"); err != nil {
		t.Fatalf("switch back to Side by Side failed: %v", err)
	}

	// Staged: HEAD (4x3) vs :0 (6x4)
	rs.SelectedFileStaged.Set(true)
	tt.Frame()
	waitForText("4x3 → 6x4")
	if tt.HasText("Unable to display this image") {
		t.Fatalf("unexpected decode error in staged WebP diff, texts=%q", tt.Texts())
	}

	// Staged rename with OldPath: HEAD:logo.webp (4x3) vs :0:renamed.webp (6x4)
	git("mv", "logo.webp", "renamed.webp")
	if err := os.WriteFile(filepath.Join(dir, "renamed.webp"), stagedWebP, 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "renamed.webp")
	oldPath := "logo.webp"
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: repoID,
		Branch: "main",
		Files: []domain.FileChange{
			{Path: "renamed.webp", OldPath: &oldPath, Kind: domain.FileStatusKindRenamed, Staged: true},
		},
	})
	rs.SelectedFile.Set("renamed.webp")
	rs.SelectedFileStaged.Set(true)
	tt.Frame()
	waitForText("renamed.webp")
	waitForText("4x3 → 6x4")
	if tt.HasText("Unable to display this image") {
		t.Fatalf("unexpected decode error in renamed staged WebP diff, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestChangesImageDiffLayoutAndToolbarHeadless(t *testing.T) {
	makePNG := func(w, h int, c color.RGBA) []byte {
		t.Helper()
		img := image.NewRGBA(image.Rect(0, 0, w, h))
		for y := 0; y < h; y++ {
			for x := 0; x < w; x++ {
				img.SetRGBA(x, y, c)
			}
		}
		var buf bytes.Buffer
		if err := png.Encode(&buf, img); err != nil {
			t.Fatalf("encode png: %v", err)
		}
		return buf.Bytes()
	}

	dir := t.TempDir()
	git := func(args ...string) {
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
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	git("init", "-b", "main")
	if err := os.WriteFile(filepath.Join(dir, "main.go"), []byte("package main\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "main.go")
	git("commit", "-m", "chore: initial commit")

	if err := os.WriteFile(filepath.Join(dir, "main.go"), []byte("package main\nfunc hi() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	const imgRelPath = "apps/client/public/assets/ui/character_bg.png"
	if err := os.MkdirAll(filepath.Join(dir, filepath.Dir(imgRelPath)), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, imgRelPath), makePNG(1920, 1080, color.RGBA{R: 255, G: 0, B: 255, A: 255}), 0o644); err != nil {
		t.Fatal(err)
	}

	db, err := storage.OpenAt(filepath.Join(t.TempDir(), "state.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	a, err := app.NewAppContext(app.Options{
		Workspaces: storage.NewSQLiteWorkspaceRepo(db),
		Settings:   storage.NewSQLiteAppSettingsRepo(db),
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = a.Close() })

	ctx := context.Background()
	ws, err := a.CreateWorkspace(ctx, "ChangesLayout")
	if err != nil {
		t.Fatal(err)
	}
	ws.Repos, err = a.AddLocalRepos(ctx, ws.ID, []string{dir})
	if err != nil || len(ws.Repos) == 0 {
		t.Fatalf("AddLocalRepos failed: %v", err)
	}
	repoID := ws.Repos[0].ID

	st := state.NewAppState(a, nil, nil)
	posted := make(chan func(), 64)
	doneCh := make(chan struct{})
	defer close(doneCh)
	st.SetPostFunc(func(fn func()) {
		select {
		case posted <- fn:
		case <-doneCh:
		}
	})
	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(repoID)

	rs := st.RepoState(repoID)
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: repoID,
		Branch: "main",
		Files: []domain.FileChange{
			{Path: imgRelPath, Kind: domain.FileStatusKindAdded, Staged: false},
			{Path: "main.go", Kind: domain.FileStatusKindModified, Staged: false},
		},
	})
	rs.SelectedFile.Set(imgRelPath)
	rs.SelectedFileStaged.Set(false)

	tt := ui.NewTester(func() { View(st, nil) }, 1000, 640)
	t.Cleanup(tt.Close)

	waitForText := func(want string) {
		t.Helper()
		dl := time.After(10 * time.Second)
		for !tt.HasText(want) {
			select {
			case fn := <-posted:
				fn()
				tt.Frame()
			case <-dl:
				t.Fatalf("timed out waiting for %q; texts=%q", want, tt.Texts())
			}
		}
	}

	waitForText("0x0 → 1920x1080")
	waitForText("1920x1080 (")

	// Toolbar hides text-diff controls and avoids duplicating file path inside imagediff.
	for _, unexpected := range []string{"Unified", "Side by side", "Blame", "Explain"} {
		if tt.HasText(unexpected) {
			t.Fatalf("expected toolbar to hide %q for image file, texts=%q", unexpected, tt.Texts())
		}
	}
	pathCount := 0
	for _, txt := range tt.Texts() {
		if txt == imgRelPath {
			pathCount++
		}
	}
	if pathCount > 1 {
		t.Fatalf("expected full image path not duplicated across toolbar and imagediff, got %d in %q", pathCount, tt.Texts())
	}

	findExactContaining := func(substr string) ui.Rect {
		t.Helper()
		for _, txt := range tt.Texts() {
			if strings.Contains(txt, substr) {
				if r, ok := tt.Find(txt); ok {
					return r
				}
			}
		}
		t.Fatalf("missing text containing %q in %q", substr, tt.Texts())
		return ui.Rect{}
	}

	assertGeometryAt := func(vpW, vpH int) {
		t.Helper()
		oldR, ok1 := tt.Find("Old")
		newR, ok2 := tt.Find("New")
		if !ok1 || !ok2 {
			t.Fatalf("missing Old/New panel headers at %dx%d, texts=%q", vpW, vpH, tt.Texts())
		}
		if oldR.H >= 30 || newR.H >= 30 {
			t.Fatalf("panel header wrapped at %dx%d: old=%+v new=%+v", vpW, vpH, oldR, newR)
		}
		if math.Abs(float64(oldR.Y-newR.Y)) > 4 {
			t.Fatalf("panel headers misaligned at %dx%d: old=%+v new=%+v", vpW, vpH, oldR, newR)
		}
		if newR.X <= oldR.X+oldR.W {
			t.Fatalf("panels collapsed horizontally at %dx%d: old=%+v new=%+v", vpW, vpH, oldR, newR)
		}
		metaR := findExactContaining("1920x1080 (")
		if metaR.H >= 30 || metaR.X+metaR.W > float32(vpW) {
			t.Fatalf("right metadata overflowed at %dx%d: meta=%+v", vpW, vpH, metaR)
		}

		img := tt.Image()
		b := img.Bounds()
		var (
			pxRect image.Rectangle
			count  int
		)
		for y := b.Min.Y; y < b.Max.Y; y++ {
			rowOff := (y - b.Min.Y) * img.Stride
			for x := b.Min.X; x < b.Max.X; x++ {
				off := rowOff + (x-b.Min.X)*4
				r, g, bl, al := img.Pix[off], img.Pix[off+1], img.Pix[off+2], img.Pix[off+3]
				if r > 210 && g < 45 && bl > 210 && al > 220 {
					if count == 0 {
						pxRect = image.Rect(x, y, x+1, y+1)
					} else {
						pxRect = pxRect.Union(image.Rect(x, y, x+1, y+1))
					}
					count++
				}
			}
		}
		if count < 4000 {
			t.Fatalf("expected scaled magenta image in right panel at %dx%d, got count=%d rect=%v", vpW, vpH, count, pxRect)
		}
		if pxRect.Min.X < int(newR.X)-10 || pxRect.Max.X > vpW-12 {
			t.Fatalf("image out of right panel bounds at %dx%d: px=%v newHdr=%+v", vpW, vpH, pxRect, newR)
		}
		if pxRect.Min.Y <= int(newR.Y) || pxRect.Max.Y > vpH-12 {
			t.Fatalf("image clipped past toolbar or bottom viewport at %dx%d: px=%v newHdr=%+v", vpW, vpH, pxRect, newR)
		}
		ratio := float64(pxRect.Dx()) / float64(pxRect.Dy())
		if math.Abs(ratio-16.0/9.0) > 0.1 {
			t.Fatalf("aspect ratio distorted at %dx%d: ratio=%.3f rect=%v", vpW, vpH, ratio, pxRect)
		}
	}

	assertGeometryAt(1000, 640)
	tt.Resize(1200, 760)
	tt.Frame()
	assertGeometryAt(1200, 760)
	tt.Resize(760, 480)
	tt.Frame()
	assertGeometryAt(760, 480)

	// Switching to a Go text file restores Explain, Blame, Unified, and Side by side controls.
	rs.SelectedFile.Set("main.go")
	tt.Frame()
	for _, want := range []string{"Explain", "Blame", "Unified", "Side by side"} {
		if !tt.HasText(want) {
			t.Fatalf("expected %q toolbar control restored for text file, texts=%q", want, tt.Texts())
		}
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
