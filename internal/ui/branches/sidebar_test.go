package branches

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/i18n"
	"github.com/Yangshifu1024/GitWave/internal/ui/state"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

func TestSidebarSectionsExpandAndCollapseHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	rs := st.RepoState("repo-1")
	rs.Branches.Set([]domain.BranchInfo{
		{Name: "main", Kind: domain.BranchKindLocal, IsCurrent: true, LastCommitSHA: "aaaa1111"},
		{Name: "feature/login", Kind: domain.BranchKindLocal, LastCommitSHA: "bbbb2222"},
		{Name: "origin/main", Kind: domain.BranchKindRemote, LastCommitSHA: "aaaa1111"},
	})

	newBranchOpen := ui.NewSignal(false)
	newFromSHA := ui.NewSignal("")

	tt := ui.NewTester(func() {
		ui.Column().Children(func() {
			SidebarList(st, rs, newBranchOpen, newFromSHA)
			TagsSidebarSection(st, rs)
			WorktreesSidebarSection(st, rs)
			SubmodulesSidebarSection(st, rs)
			StashesSidebarSection(st, rs)
			RemotesSidebarSection(st, rs)
		})
	}, 360, 960)
	t.Cleanup(tt.Close)

	// Local branches start expanded; folder branch and leaf should be visible.
	if !tt.HasText("feature") || !tt.HasText("login") {
		t.Fatalf("expected expanded branch folder & leaf, texts=%q", tt.Texts())
	}

	// Expand Remote and all collapsible sidebar sections.
	for _, header := range []string{"Remote", "Tags", "Worktrees", "Submodules", "Stash", "Remotes"} {
		if err := tt.Click(header); err != nil {
			t.Fatalf("click section %q: %v", header, err)
		}
	}
	tt.Frame()

	for _, emptyText := range []string{"No tags yet", "No worktrees", "No submodules", "No stashes", "No remotes"} {
		if !tt.HasText(emptyText) {
			t.Fatalf("expected empty text %q, texts=%q", emptyText, tt.Texts())
		}
	}

	// Populating data reactively switches empty states to rows.
	wtBranch := "main"
	rs.Tags.Set([]gitcli.TagInfo{{Name: "v1.0.0", TargetSHA: "aaaa1111bbbb2222"}})
	rs.Worktrees.Set([]domain.WorktreeInfo{{Name: "wt-main", Path: "/tmp/wt-main", IsMain: true, Branch: &wtBranch}})
	rs.Submodules.Set([]gitcli.SubmoduleInfo{{Name: "sub-a", Path: "deps/sub-a", URL: "https://example.com/sub.git", Initialized: true}})
	rs.Stashes.Set([]domain.StashEntry{{Index: 0, Message: "WIP stash", OID: "1234abcd"}})
	rs.Remotes.Set([]gitcli.RemoteInfo{{Name: "origin", URL: "https://example.com/repo.git"}})
	tt.Frame()

	for _, itemText := range []string{"v1.0.0", "wt-main", "sub-a", "WIP stash", "origin"} {
		if !tt.HasText(itemText) {
			t.Fatalf("expected populated item %q, texts=%q", itemText, tt.Texts())
		}
	}
	for _, emptyText := range []string{"No tags yet", "No worktrees", "No submodules", "No stashes", "No remotes"} {
		if tt.HasText(emptyText) {
			t.Fatalf("unexpected empty text %q after populating items, texts=%q", emptyText, tt.Texts())
		}
	}

	// Clicking branch folder row collapses and re-expands its children.
	if err := tt.Click("feature"); err != nil {
		t.Fatalf("click feature folder to collapse: %v", err)
	}
	tt.Frame()
	if tt.HasText("login") {
		t.Fatalf("expected login hidden when feature folder collapsed, texts=%q", tt.Texts())
	}
	if err := tt.Click("feature"); err != nil {
		t.Fatalf("click feature folder to expand: %v", err)
	}
	tt.Frame()
	if !tt.HasText("login") {
		t.Fatalf("expected login visible when feature folder re-expanded, texts=%q", tt.Texts())
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}
