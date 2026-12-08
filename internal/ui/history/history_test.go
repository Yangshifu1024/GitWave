package history

import (
	"testing"
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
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

	// Open search panel and verify main table stays intact
	if err := tt.Click("Search commits"); err != nil {
		t.Fatalf("click Search: %v", err)
	}
	tt.Frame()
	if !rs.HistorySearchOpen.Peek() {
		t.Fatal("expected HistorySearchOpen true after clicking Search")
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
