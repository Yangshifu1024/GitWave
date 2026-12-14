package changes

import (
	"context"
	"encoding/base64"
	"fmt"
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
