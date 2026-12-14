package history

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/binary"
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

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/storage"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
)

func TestHistoryGraphAndBlameHeadless(t *testing.T) {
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
	now := time.Now().Unix()
	rs.WorkingCopy.Set(domain.WorkingCopy{RepoID: "repo-1", Branch: "main", SHA: "aaaa1111bbbb2222"})
	rs.Commits.Set([]domain.CommitSummary{
		{
			SHA:            "aaaa1111bbbb2222",
			Author:         "Alice",
			Time:           now,
			MessageSummary: "feat: initial v2",
			Lane:           0,
			Parents:        []string{"cccc3333dddd4444"},
			Refs:           []domain.CommitRef{{Name: "main", Kind: domain.CommitRefLocalBranch}},
		},
		{
			SHA:            "cccc3333dddd4444",
			Author:         "Bob",
			Time:           now - 60,
			MessageSummary: "fixup! feat: initial v2",
			Lane:           2,
		},
	})
	rs.SelectedCommit.Set("aaaa1111bbbb2222")
	rs.CommitDetails.Set(&domain.CommitDetails{
		SHA:         "aaaa1111bbbb2222",
		Author:      "Alice",
		AuthorEmail: "alice@example.com",
		Time:        now,
		MessageFull: "feat: initial v2\n\nDetailed commit body text.",
		Parents:     []string{"cccc3333dddd4444"},
		Files: []domain.FileSummary{
			{Path: "README.md", Kind: domain.FileStatusAdded, Additions: 5, LineCountsKnown: true},
			{Path: "src/app.go", Kind: domain.FileStatusModified, Additions: 12, Deletions: 2, LineCountsKnown: true},
		},
	})

	tt := ui.NewTester(func() {
		View(st)
	}, 1024, 680)
	t.Cleanup(tt.Close)

	if !tt.HasText("Graph") || !tt.HasText("Commit") || !tt.HasText("Refs") {
		t.Fatalf("expected table header columns in history view, texts=%q", tt.Texts())
	}
	if !tt.HasText("feat: initial v2") || !tt.HasText("README.md") || !tt.HasText("src") || !tt.HasText("app.go") {
		t.Fatalf("expected commit summary and directory tree in history view, texts=%q", tt.Texts())
	}
	if !tt.HasText("Apply all fixups (1)") {
		t.Fatalf("expected Apply All Fixups button for fixup! commit, texts=%q", tt.Texts())
	}
	if gotW := GraphColumnWidth(rs); gotW != 72 {
		t.Fatalf("GraphColumnWidth for maxLane=2 = %v, want 72", gotW)
	}

	// Open search panel and verify main table stays intact + search field auto-focuses
	if err := tt.Click("Search commits"); err != nil {
		t.Fatalf("click Search: %v", err)
	}
	tt.Frame()
	if !rs.HistorySearchOpen.Peek() {
		t.Fatal("expected HistorySearchOpen true after clicking Search")
	}
	if active, _ := tt.TextInputActive(); !active {
		t.Fatal("expected SearchField to auto-focus after clicking Search commits")
	}
	tt.Type("initial")
	tt.Frame()
	if got := rs.SearchQuery.Peek(); got != "initial" {
		t.Fatalf("SearchQuery = %q, want %q", got, "initial")
	}

	// Verify Blame panel
	rs.BlamePath.Set("README.md")
	rs.BlameLines.Set([]domain.BlameLine{
		{LineNo: 1, SHA: "aaaa1111bbbb2222", Author: "Alice", Time: now, Content: "# GitWave"},
	})
	rs.DetailMode.Set(state.DetailBlame)
	tt.Frame()

	if !tt.HasText("# GitWave") {
		t.Fatalf("expected blame content, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestResponsiveBreakpointsAndDirectoryTreeSorting(t *testing.T) {
	refs, author, tm := ColumnVisibility(1000)
	if !refs || !author || !tm {
		t.Fatal(">=875 should show all columns")
	}
	refs, author, tm = ColumnVisibility(700)
	if !refs || author || !tm {
		t.Fatal(">=675 should hide Author only")
	}
	refs, author, tm = ColumnVisibility(500)
	if !refs || author || tm {
		t.Fatal(">=485 should hide Author and Time")
	}
	refs, author, tm = ColumnVisibility(400)
	if refs || author || tm {
		t.Fatal("<485 should show Graph, Commit, Message only")
	}

	tree := buildFilesTree([]domain.FileSummary{
		{Path: "z.txt"},
		{Path: "a/b.go"},
		{Path: "a/a.go"},
	})
	if len(tree.dirs) != 1 || tree.dirs[0].name != "a" || len(tree.dirs[0].files) != 2 {
		t.Fatalf("unexpected tree layout: %+v", tree)
	}
	if tree.dirs[0].files[0].Path != "a/a.go" {
		t.Fatalf("expected sorted files inside directory, got %+v", tree.dirs[0].files)
	}
}

func TestCollapseCommitRefs(t *testing.T) {
	t.Run("merges matching local and remote branch", func(t *testing.T) {
		got := collapseCommitRefs([]domain.CommitRef{
			{Name: "main", Kind: domain.CommitRefLocalBranch},
			{Name: "origin/main", Kind: domain.CommitRefRemoteBranch},
		})
		if len(got) != 1 {
			t.Fatalf("got %d refs, want 1: %+v", len(got), got)
		}
		if got[0].Name != "main" || got[0].Kind != domain.CommitRefLocalBranch || got[0].Tooltip != "main (origin/main)" {
			t.Fatalf("unexpected merged ref: %+v", got[0])
		}
	})

	t.Run("merges slash branch marked remote with origin prefix", func(t *testing.T) {
		got := collapseCommitRefs([]domain.CommitRef{
			{Name: "feature/ui", Kind: domain.CommitRefRemoteBranch},
			{Name: "origin/feature/ui", Kind: domain.CommitRefRemoteBranch},
		})
		if len(got) != 1 {
			t.Fatalf("got %d refs, want 1: %+v", len(got), got)
		}
		if got[0].Name != "feature/ui" || got[0].Kind != domain.CommitRefLocalBranch || got[0].Tooltip != "feature/ui (origin/feature/ui)" {
			t.Fatalf("unexpected merged slash ref: %+v", got[0])
		}
	})

	t.Run("keeps unmatched remote and tag", func(t *testing.T) {
		got := collapseCommitRefs([]domain.CommitRef{
			{Name: "v2-go", Kind: domain.CommitRefLocalBranch},
			{Name: "origin/v2-go", Kind: domain.CommitRefRemoteBranch},
			{Name: "origin/main", Kind: domain.CommitRefRemoteBranch},
			{Name: "v1.7.4", Kind: domain.CommitRefTag},
		})
		if len(got) != 3 {
			t.Fatalf("got %d refs, want 3: %+v", len(got), got)
		}
		if got[0].Name != "v2-go" || got[1].Name != "origin/main" || got[2].Name != "v1.7.4" {
			t.Fatalf("unexpected ref order/names: %+v", got)
		}
	})

	t.Run("keeps remote-only branch", func(t *testing.T) {
		got := collapseCommitRefs([]domain.CommitRef{
			{Name: "origin/release", Kind: domain.CommitRefRemoteBranch},
		})
		if len(got) != 1 || got[0].Name != "origin/release" || got[0].Kind != domain.CommitRefRemoteBranch {
			t.Fatalf("unexpected remote-only ref: %+v", got)
		}
	})
}

func TestHistoryLocateCommitScrollsIntoViewHeadless(t *testing.T) {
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
	now := time.Now().Unix()
	commits := make([]domain.CommitSummary, 80)
	for i := range commits {
		var parents []string
		if i+1 < len(commits) {
			parents = []string{fmt.Sprintf("sha-%04d", i+1)}
		}
		commits[i] = domain.CommitSummary{
			SHA:            fmt.Sprintf("sha-%04d", i),
			Author:         "Alice",
			Time:           now - int64(i*60),
			MessageSummary: fmt.Sprintf("commit #%d", i),
			Parents:        parents,
		}
	}
	rs.Commits.Set(commits)

	tt := ui.NewTester(func() {
		View(st)
	}, 1024, 680)
	t.Cleanup(tt.Close)

	if !tt.HasText("commit #0") {
		t.Fatalf("expected top commit #0 visible initially, texts=%q", tt.Texts())
	}
	if tt.HasText("commit #50") {
		t.Fatalf("expected commit #50 initially outside viewport, texts=%q", tt.Texts())
	}

	st.LocateCommit("ws-1", "repo-1", "sha-0050")
	tt.Frame()
	if got := rs.SelectedCommit.Peek(); got != "sha-0050" {
		t.Fatalf("SelectedCommit = %q, want sha-0050", got)
	}
	if !tt.HasText("commit #50") {
		t.Fatalf("expected commit #50 scrolled into view after LocateCommit, texts=%q", tt.Texts())
	}
	if tt.HasText("commit #0") {
		t.Fatalf("expected viewport scrolled away from commit #0, texts=%q", tt.Texts())
	}
	if r50, ok := tt.Find("commit #50"); !ok || r50.Y <= 100 || r50.Y >= 260 {
		t.Fatalf("expected commit #50 vertically centered in list viewport, got rect=%+v ok=%v", r50, ok)
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}

	// Verify pending locate works when switching back from Changes to History (fresh list mount after unmount)
	tt.Close()
	rs.ActiveTab.Set(state.TabChanges)
	st.LocateCommit("ws-1", "repo-1", "sha-0065")
	rs.ActiveTab.Set(state.TabHistory)
	tt1 := ui.NewTester(func() {
		View(st)
	}, 1024, 680)
	t.Cleanup(tt1.Close)
	if !tt1.HasText("commit #65") {
		t.Fatalf("expected commit #65 visible when mounting History after LocateCommit, texts=%q", tt1.Texts())
	}

	if u := tt1.Untracked(); len(u) > 0 {
		t.Errorf("tt1 untracked signal reads: %v", u)
	}
	if ow := tt1.OwnedWrites(); len(ow) > 0 {
		t.Errorf("tt1 owned signal writes: %v", ow)
	}
}

func TestHistoryHeaderRefreshPlacementAndLoadingHeadless(t *testing.T) {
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
	rs.Branches.Set([]domain.BranchInfo{
		{Name: "main", Kind: domain.BranchKindLocal, IsCurrent: true, LastCommitSHA: "aaaa1111"},
	})

	tt := ui.NewTester(func() {
		View(st)
	}, 1024, 680)
	t.Cleanup(tt.Close)
	tt.Frame()

	branchRect, ok := tt.Find("main")
	if !ok {
		t.Fatalf("expected branch picker 'main' rect, texts=%q", tt.Texts())
	}
	refreshRect, ok := tt.Find("Refresh")
	if !ok {
		t.Fatalf("expected Refresh button rect, texts=%q", tt.Texts())
	}
	searchRect, ok := tt.Find("Search commits")
	if !ok {
		t.Fatalf("expected Search commits button rect, texts=%q", tt.Texts())
	}
	if branchRect.X+branchRect.W > refreshRect.X {
		t.Fatalf("expected Refresh right of branch picker: branch=%+v refresh=%+v", branchRect, refreshRect)
	}
	if refreshRect.X+refreshRect.W >= searchRect.X {
		t.Fatalf("expected Refresh left of Search commits: refresh=%+v search=%+v", refreshRect, searchRect)
	}
	if _, ok := tt.Find("Toggle navigator"); ok {
		t.Fatal("unexpected Toggle navigator button in history header")
	}
	if _, ok := tt.Find("Focus diff"); ok {
		t.Fatal("unexpected Focus diff button in history header")
	}

	rs.Refreshing.Set(true)
	tt.Frame()
	if _, ok := tt.Find("Refresh"); !ok {
		t.Fatalf("expected Refresh button still mounted while refreshing")
	}

	rs.Refreshing.Set(false)
	tt.Frame()
	if _, ok := tt.Find("Refresh"); !ok {
		t.Fatalf("expected Refresh button mounted after refresh completes")
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestCommitChangedFilesDefaultSingleFolderAndToggleAllHeadless(t *testing.T) {
	files := []domain.FileSummary{
		{Path: "README.md", Kind: domain.FileStatusModified},
		{Path: "internal/app/run.go", Kind: domain.FileStatusModified},
		{Path: "docs/sub/guide.md", Kind: domain.FileStatusAdded},
	}
	if got := domain.FirstTreeFilePath(files); got != "docs/sub/guide.md" {
		t.Fatalf("FirstTreeFilePath = %q, want %q", got, "docs/sub/guide.md")
	}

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
	now := time.Now().Unix()
	rs.SelectedCommitFile.Set("docs/sub/guide.md")
	rs.CommitDetails.Set(&domain.CommitDetails{
		SHA:         "aaaa1111bbbb2222",
		Author:      "Alice",
		AuthorEmail: "alice@example.com",
		Time:        now,
		MessageFull: "feat: multi-dir commit",
		Files:       files,
	})

	tt := ui.NewTester(func() {
		CommitDetailsPane(st, rs)
	}, 960, 520)
	t.Cleanup(tt.Close)

	// Initially only the selected file's ancestor folders (docs -> sub -> guide.md) are expanded;
	// sibling folder "internal" is collapsed so "app" and "run.go" are hidden.
	if !tt.HasText("docs") || !tt.HasText("sub") || !tt.HasText("guide.md") || !tt.HasText("internal") || !tt.HasText("README.md") {
		t.Fatalf("expected selected file path expanded and top-level entries visible, texts=%q", tt.Texts())
	}
	if tt.HasText("app") || tt.HasText("run.go") {
		t.Fatalf("expected unselected folder 'internal' collapsed initially, texts=%q", tt.Texts())
	}

	// Click "Expand all folders" icon button -> expands all folders
	if err := tt.Click("Expand all folders"); err != nil {
		t.Fatalf("click Expand all folders: %v", err)
	}
	tt.Frame()
	if !tt.HasText("app") || !tt.HasText("run.go") {
		t.Fatalf("expected all folders expanded after clicking Expand all folders, texts=%q", tt.Texts())
	}

	// Click "Collapse all folders" icon button -> collapses all folders
	if err := tt.Click("Collapse all folders"); err != nil {
		t.Fatalf("click Collapse all folders: %v", err)
	}
	tt.Frame()
	if tt.HasExactText("sub") || tt.HasExactText("guide.md") || tt.HasExactText("app") || tt.HasExactText("run.go") {
		t.Fatalf("expected all nested folders collapsed after clicking Collapse all folders, texts=%q", tt.Texts())
	}
	if !tt.HasText("docs") || !tt.HasText("internal") || !tt.HasText("README.md") {
		t.Fatalf("expected top-level folders and root file still visible, texts=%q", tt.Texts())
	}

	// Switching to a new commit resets tree expansion to only the new commit's default selected file's folders
	nextFiles := []domain.FileSummary{
		{Path: "pkg/net/client.go", Kind: domain.FileStatusModified},
		{Path: "cmd/main.go", Kind: domain.FileStatusAdded},
	}
	rs.SelectedCommitFile.Set(domain.FirstTreeFilePath(nextFiles))
	rs.CommitDetails.Set(&domain.CommitDetails{
		SHA:         "cccc3333dddd4444",
		Author:      "Bob",
		AuthorEmail: "bob@example.com",
		Time:        now,
		MessageFull: "fix: second commit",
		Files:       nextFiles,
	})
	tt.Frame()
	if !tt.HasText("cmd") || !tt.HasText("main.go") || !tt.HasText("pkg") {
		t.Fatalf("expected cmd/main.go expanded on new commit, texts=%q", tt.Texts())
	}
	if tt.HasText("net") || tt.HasText("client.go") {
		t.Fatalf("expected unselected pkg folder collapsed on new commit, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestCommitHeaderMessageExpandToggleHeadless(t *testing.T) {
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
	rs.CommitDetails.Set(&domain.CommitDetails{
		SHA:         "aaaa1111bbbb2222",
		Author:      "Alice",
		AuthorEmail: "alice@example.com",
		Time:        time.Now().Unix(),
		MessageFull: "feat: subject line\n\nDetailed commit body text.",
	})

	tt := ui.NewTester(func() {
		CommitDetailsPane(st, rs)
	}, 960, 520)
	t.Cleanup(tt.Close)
	tt.Frame()

	if rs.CommitHeaderExpanded.Peek() {
		t.Fatal("expected CommitHeaderExpanded initially false")
	}
	if tt.HasText("Detailed commit body text.") {
		t.Fatalf("expected commit body hidden before expanding, texts=%q", tt.Texts())
	}

	if err := tt.Click("Expand commit message"); err != nil {
		t.Fatalf("click Expand commit message: %v", err)
	}
	tt.Frame()
	if !rs.CommitHeaderExpanded.Peek() {
		t.Fatal("expected CommitHeaderExpanded true after clicking toggle")
	}
	if !tt.HasText("Detailed commit body text.") {
		t.Fatalf("expected commit body visible after expanding, texts=%q", tt.Texts())
	}
	if _, ok := tt.Find("Collapse commit message"); !ok {
		t.Fatalf("expected Collapse commit message button after expanding")
	}

	if err := tt.Click("Collapse commit message"); err != nil {
		t.Fatalf("click Collapse commit message: %v", err)
	}
	tt.Frame()
	if rs.CommitHeaderExpanded.Peek() {
		t.Fatal("expected CommitHeaderExpanded false after collapsing")
	}
	if tt.HasText("Detailed commit body text.") {
		t.Fatalf("expected commit body hidden after collapsing, texts=%q", tt.Texts())
	}
	if _, ok := tt.Find("Expand commit message"); !ok {
		t.Fatalf("expected Expand commit message button after collapsing")
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestGraphColumnWidthForViewportAndMetrics(t *testing.T) {
	st := state.NewAppState(nil, nil, nil)
	rs := st.RepoState("repo-1")
	rs.Commits.Set([]domain.CommitSummary{
		{SHA: "aaa", Lane: 2},
	})
	if got := GraphColumnWidth(rs); got != 72 {
		t.Fatalf("GraphColumnWidth(maxLane=2) = %v, want 72", got)
	}

	// 21 lanes (0..20)
	rs.Commits.Set([]domain.CommitSummary{
		{SHA: "aaa", Lane: 20},
	})
	if got := GraphColumnWidthForViewport(rs, 0); got != 240 {
		t.Fatalf("GraphColumnWidthForViewport(0) = %v, want 240", got)
	}
	if got := GraphColumnWidthForViewport(rs, 1280); got != 240 {
		t.Fatalf("GraphColumnWidthForViewport(1280) = %v, want 240", got)
	}
	if got := GraphColumnWidthForViewport(rs, 800); got != 176 {
		t.Fatalf("GraphColumnWidthForViewport(800) = %v, want 176", got)
	}
	if got := GraphColumnWidthForViewport(rs, 480); got != 120 {
		t.Fatalf("GraphColumnWidthForViewport(480) = %v, want 120", got)
	}

	// Uncompressed metrics for small lane count
	mSmall := computeGraphMetrics(72, 2)
	if mSmall.pitch != 16 || mSmall.padX != 12 || mSmall.nodeRadius != 4 || mSmall.haloRadius != 6.5 || mSmall.strokeW != 1.75 {
		t.Fatalf("unexpected uncompressed metrics: %+v", mSmall)
	}

	// Smoothly compressed metrics for 21 lanes inside 240px cell
	mDense := computeGraphMetrics(240, 20)
	if mDense.pitch < graphMinPitch || mDense.pitch >= graphDefaultPitch {
		t.Fatalf("expected compressed pitch in [%v, %v), got %v", graphMinPitch, graphDefaultPitch, mDense.pitch)
	}
	if leftEdge := mDense.laneX(0, 0) - mDense.haloRadius; leftEdge < 0 {
		t.Fatalf("expected lane 0 halo left edge >= 0, got %v", leftEdge)
	}
	if rightEdge := mDense.laneX(0, 20) + mDense.haloRadius; rightEdge > 240 {
		t.Fatalf("expected lane 20 halo right edge <= 240, got %v", rightEdge)
	}

	// Extreme lane count clamps pitch to minimum and padX to compact pad
	mExtreme := computeGraphMetrics(240, 60)
	if mExtreme.pitch != graphMinPitch || mExtreme.padX != graphCompactPad {
		t.Fatalf("expected minimum pitch=%v padX=%v, got %+v", graphMinPitch, graphCompactPad, mExtreme)
	}

	// Edge cases: non-positive cell width, ultra-narrow cell, zero maxLane
	mZeroW := computeGraphMetrics(0, 5)
	if mZeroW.pitch != graphDefaultPitch || mZeroW.padX != graphDefaultPad {
		t.Fatalf("expected default metrics for zero width, got %+v", mZeroW)
	}
	mTiny := computeGraphMetrics(10, 5)
	if mTiny.pitch != graphMinPitch || mTiny.padX != graphCompactPad {
		t.Fatalf("expected clamped metrics for tiny width, got %+v", mTiny)
	}
	mSingle := computeGraphMetrics(72, 0)
	if mSingle.pitch != graphDefaultPitch || mSingle.padX != graphDefaultPad {
		t.Fatalf("expected default metrics for maxLane=0, got %+v", mSingle)
	}

	// rowMaxLane considers Art lanes and handles nil RepoUIState safely
	item := GraphItem{
		Commit: domain.CommitSummary{Lane: 1},
		Art: domain.RowArt{
			Through:  []uint32{4},
			Incoming: []uint32{7},
			Outgoing: []uint32{3},
		},
	}
	if got := rowMaxLane(nil, item); got != 7 {
		t.Fatalf("rowMaxLane(nil, item) = %d, want 7", got)
	}
	if got := rowMaxLane(rs, item); got != 20 {
		t.Fatalf("rowMaxLane(rs, item) = %d, want 20", got)
	}
}

func TestHistoryGraphHighLaneCountAlignmentHeadless(t *testing.T) {
	commits := make([]domain.CommitSummary, 0, 22)
	now := time.Now().Unix()
	baseSHA := "22d0b83100000000"
	for lane := uint32(0); lane <= 20; lane++ {
		commits = append(commits, domain.CommitSummary{
			SHA:            fmt.Sprintf("ab%02d0000deadbeef", lane),
			Author:         "Alice",
			Time:           now - int64(lane*60),
			MessageSummary: fmt.Sprintf("fix(branch-%d): parallel branch commit", lane),
			Lane:           lane,
			Parents:        []string{baseSHA},
		})
	}
	commits = append(commits, domain.CommitSummary{
		SHA:            baseSHA,
		Author:         "Alice",
		Time:           now - 3600,
		MessageSummary: "fix(base): convergence commit",
		Lane:           0,
	})

	for _, width := range []float32{1280, 480} {
		t.Run(fmt.Sprintf("width_%d", int(width)), func(t *testing.T) {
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
			rs.WorkingCopy.Set(domain.WorkingCopy{RepoID: "repo-1", Branch: "main", SHA: baseSHA})
			rs.Commits.Set(commits)

			tt := ui.NewTester(func() {
				View(st)
			}, width, 680)
			t.Cleanup(tt.Close)
			tt.Frame()

			graphHeader, ok := tt.Find("Graph")
			if !ok {
				t.Fatalf("expected Graph header, texts=%q", tt.Texts())
			}
			commitHeader, ok := tt.Find("Commit")
			if !ok {
				t.Fatalf("expected Commit header, texts=%q", tt.Texts())
			}
			if _, ok := tt.Find("Message"); !ok {
				t.Fatalf("expected Message header, texts=%q", tt.Texts())
			}
			rowSHA, ok := tt.Find("ab000000")
			if !ok {
				t.Fatalf("expected first commit short SHA ab000000, texts=%q", tt.Texts())
			}

			wantGraphW := GraphColumnWidthForViewport(rs, width)
			if graphHeader.W < wantGraphW-1 || graphHeader.W > wantGraphW+1 {
				t.Fatalf("graphHeader.W = %v, want %v", graphHeader.W, wantGraphW)
			}
			diffX := commitHeader.X - rowSHA.X
			if diffX < -1 || diffX > 1 {
				t.Fatalf("Commit header X (%v) misaligned with row SHA X (%v)", commitHeader.X, rowSHA.X)
			}
			if rowSHA.X < graphHeader.X+wantGraphW {
				t.Fatalf("row SHA X (%v) overlaps graph column [%v, %v)", rowSHA.X, graphHeader.X, graphHeader.X+wantGraphW)
			}

			// Simulate pagination increasing MaxGraphLane while column width remains clamped;
			// mounted rows should repaint cleanly without untracked signal reads or owned writes.
			nextCommits := append([]domain.CommitSummary(nil), commits...)
			nextCommits = append(nextCommits, domain.CommitSummary{
				SHA:            "cd280000deadbeef",
				Author:         "Alice",
				Time:           now - 7200,
				MessageSummary: "fix(deep): deeper lane commit",
				Lane:           28,
			})
			rs.Commits.Set(nextCommits)
			tt.Frame()

			if gotW := GraphColumnWidthForViewport(rs, width); gotW != wantGraphW {
				t.Fatalf("expected clamped width to remain %v after lane growth, got %v", wantGraphW, gotW)
			}
			if u := tt.Untracked(); len(u) > 0 {
				t.Errorf("untracked signal reads: %v", u)
			}
			if ow := tt.OwnedWrites(); len(ow) > 0 {
				t.Errorf("owned signal writes: %v", ow)
			}
		})
	}

	// Verify nil viewportWidth callback does not panic in RenderGraphHeader / RenderGraphRow
	stNil := state.NewAppState(nil, nil, nil)
	rsNil := stNil.RepoState("repo-1")
	ttNil := ui.NewTester(func() {
		RenderGraphHeader(stNil, rsNil, nil)
		RenderGraphRow(stNil, rsNil, GraphItem{Commit: commits[0]}, nil)
	}, 960, 120)
	t.Cleanup(ttNil.Close)
	ttNil.Frame()
	if !ttNil.HasText("Graph") || !ttNil.HasText("ab000000") {
		t.Fatalf("expected nil viewportWidth render to succeed, texts=%q", ttNil.Texts())
	}
}

func TestCommitSignatureBadgeFollowsVerificationResult(t *testing.T) {
	st := state.NewAppState(nil, nil, nil)
	sig := ui.NewSignal[*domain.CommitSignature](nil)
	tt := ui.NewTester(func() {
		renderFullWidthCommitHeader(st, st.RepoState("repo"), &domain.CommitDetails{SHA: "aaaa", MessageFull: "subject"}, sig.Get)
	}, 800, 250)
	t.Cleanup(tt.Close)
	if tt.HasText("Verified") || tt.HasText("Unverified") {
		t.Fatal("unsigned commit shows a signature")
	}
	for _, tc := range []struct {
		state domain.SignatureStatus
		label string
	}{{domain.SignatureVerified, "Verified"}, {domain.SignatureInvalid, "Invalid signature"}, {domain.SignatureUnverified, "Unverified"}} {
		sig.Set(&domain.CommitSignature{Status: tc.state, Signer: "Alice", Fingerprint: "ABC"})
		tt.Frame()
		if !tt.HasText(tc.label) {
			t.Fatalf("missing %s badge: %v", tc.label, tt.Texts())
		}
	}
	sig.Set(nil)
	tt.Frame()
	if tt.HasText("Unverified") {
		t.Fatal("stale badge on unsigned commit")
	}
}

func TestHistoryCommitWebPImageDiffHeadless(t *testing.T) {
	mustB64 := func(s string) []byte {
		t.Helper()
		b, err := base64.StdEncoding.DecodeString(s)
		if err != nil {
			t.Fatalf("decode base64: %v", err)
		}
		return b
	}
	appendWebPXMP := func(src, xmp []byte) []byte {
		out := append([]byte(nil), src...)
		out[20] |= 0x04 // VP8X XMP metadata flag
		var hdr [8]byte
		copy(hdr[0:4], "XMP ")
		binary.LittleEndian.PutUint32(hdr[4:8], uint32(len(xmp)))
		out = append(out, hdr[:]...)
		out = append(out, xmp...)
		if len(xmp)&1 == 1 {
			out = append(out, 0)
		}
		binary.LittleEndian.PutUint32(out[4:8], uint32(len(out)-8))
		return out
	}
	sharedXMP := []byte(`<x:xmpmeta xmlns:x="adobe:ns:meta/">` + strings.Repeat("A", 512) + `</x:xmpmeta>`)
	oldWebP := mustB64("UklGRjwAAABXRUJQVlA4IDAAAADQAQCdASoEAAMAAUAmJaACdLoB+AADsAD+8ut//NgVzXPv9//S4P0uD9Lg/9KQAAA=")
	newWebP := appendWebPXMP(mustB64("UklGRl4AAABXRUJQVlA4WAoAAAAQAAAABQAAAwAAQUxQSAoAAAABB1DAiAhERP8DVlA4IC4AAACQAQCdASoGAAQAAUAmJaACdLoAA5gA/vtV4/+lwf/S4P/pcH/pcH8bss4bpAAA"), sharedXMP)
	animWebP := appendWebPXMP(mustB64("UklGRoQAAABXRUJQVlA4WAoAAAACAAAABwAABQAAQU5JTQYAAAAAAAAAAABBTk1GKAAAAAAAAAAAAAcAAAUAAGQAAAJWUDhMDwAAAC8HQAEABxD9j/4HIqL/AQBBTk1GKAAAAAAAAAAAAAcAAAUAAGQAAABWUDhMDwAAAC8HQAEABxDR//4HIqL/AQA="), sharedXMP)

	dir := t.TempDir()
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(),
			"GIT_AUTHOR_NAME=Tester",
			"GIT_AUTHOR_EMAIL=tester@example.com",
			"GIT_COMMITTER_NAME=Tester",
			"GIT_COMMITTER_EMAIL=tester@example.com",
		)
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
		return string(out)
	}
	git("init", "-b", "main")
	if err := os.WriteFile(filepath.Join(dir, "banner.webp"), oldWebP, 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "banner.webp")
	git("commit", "-m", "feat: add banner.webp")
	shaRoot := strings.TrimSpace(git("rev-parse", "HEAD"))

	if err := os.WriteFile(filepath.Join(dir, "banner.webp"), newWebP, 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "banner.webp")
	git("commit", "-m", "feat: update banner.webp")
	shaModify := strings.TrimSpace(git("rev-parse", "HEAD"))

	git("mv", "banner.webp", "hero.webp")
	if err := os.WriteFile(filepath.Join(dir, "hero.webp"), animWebP, 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "-A")
	git("commit", "-m", "feat: rename banner to hero.webp")
	shaRename := strings.TrimSpace(git("rev-parse", "HEAD"))

	git("rm", "hero.webp")
	git("commit", "-m", "chore: delete hero.webp")
	shaDelete := strings.TrimSpace(git("rev-parse", "HEAD"))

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
	ws, err := a.CreateWorkspace(ctx, "HistoryWebP")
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
	st.LoadHistoryInitial(ws.ID, repoID)
	deadline := time.After(10 * time.Second)
	for len(rs.Commits.Peek()) < 4 || rs.CommitDetails.Peek() == nil {
		select {
		case fn := <-posted:
			fn()
		case <-deadline:
			t.Fatalf("timed out loading history commits/details")
		}
	}

	tt := ui.NewTester(func() { View(st) }, 1100, 700)
	t.Cleanup(tt.Close)

	checkCommit := func(sha, wantHeader string) {
		t.Helper()
		st.SelectCommit(ws.ID, repoID, sha)
		tt.Frame()
		deadline := time.After(10 * time.Second)
		for rs.CommitDetails.Peek() == nil || rs.CommitDetails.Peek().SHA != sha || !tt.HasText(wantHeader) {
			select {
			case fn := <-posted:
				fn()
				tt.Frame()
			case <-deadline:
				t.Fatalf("commit %s: timed out waiting for %q; texts=%q", sha, wantHeader, tt.Texts())
			}
		}
		if tt.HasText("Unable to display this image") {
			t.Fatalf("commit %s: unexpected decode error, texts=%q", sha, tt.Texts())
		}
	}

	// Root commit add: 0x0 → 4x3 with Empty placeholder on Before side
	checkCommit(shaRoot, "0x0 → 4x3")
	if !tt.HasText("Empty") {
		t.Fatalf("expected Empty label for root WebP add, texts=%q", tt.Texts())
	}

	// Modify commit: 4x3 → 6x4
	checkCommit(shaModify, "4x3 → 6x4")

	// Rename + modify commit: OldPath banner.webp (6x4) → hero.webp (8x6 animated)
	checkCommit(shaRename, "6x4 → 8x6")

	// Delete commit: 8x6 → 0x0 with Empty placeholder on After side
	checkCommit(shaDelete, "8x6 → 0x0")
	if !tt.HasText("Empty") {
		t.Fatalf("expected Empty label for deleted WebP, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestHistoryImageDiffLayoutAndToolbarHeadless(t *testing.T) {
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
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(),
			"GIT_AUTHOR_NAME=Tester",
			"GIT_AUTHOR_EMAIL=tester@example.com",
			"GIT_COMMITTER_NAME=Tester",
			"GIT_COMMITTER_EMAIL=tester@example.com",
		)
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
		return string(out)
	}

	git("init", "-b", "main")
	const imgRelPath = "apps/client/public/assets/ui/character_bg.png"
	const goRelPath = "apps/client/main.go"
	if err := os.MkdirAll(filepath.Join(dir, filepath.Dir(imgRelPath)), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, imgRelPath), makePNG(1920, 1080, color.RGBA{R: 255, G: 0, B: 255, A: 255}), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, goRelPath), []byte("package main\n\nfunc main() {}\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "-A")
	git("commit", "-m", "feat: add 1920x1080 character background and main.go")
	sha := strings.TrimSpace(git("rev-parse", "HEAD"))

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
	ws, err := a.CreateWorkspace(ctx, "HistoryLayout")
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

	st.LoadHistoryInitial(ws.ID, repoID)
	deadline := time.After(10 * time.Second)
	for len(rs.Commits.Peek()) == 0 || rs.CommitDetails.Peek() == nil || rs.CommitDetails.Peek().SHA != sha {
		select {
		case fn := <-posted:
			fn()
		case <-deadline:
			t.Fatalf("timed out loading history commits/details")
		}
	}
	for {
		select {
		case fn := <-posted:
			fn()
		default:
			goto drained
		}
	}
drained:
	rs.SelectedCommitFile.Set(imgRelPath)

	tt := ui.NewTester(func() { CommitDetailsPane(st, rs) }, 1000, 640)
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

	// Toolbar hides text-diff controls and avoids duplicating file path.
	for _, unexpected := range []string{"Unified", "Side by side", "Blame"} {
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
	if pathCount != 1 {
		t.Fatalf("expected image path to appear once (toolbar only), got %d in %q", pathCount, tt.Texts())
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
		if count < 5000 {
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

	// Switching to a text file restores Unified, Side by side, and Blame controls.
	rs.SelectedCommitFile.Set(goRelPath)
	tt.Frame()
	waitForText("@@ -0,0 +1,3 @@")
	for _, want := range []string{"Unified", "Side by side", "Blame"} {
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
