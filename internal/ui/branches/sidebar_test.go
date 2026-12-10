package branches

import (
	"context"
	"sync/atomic"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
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

func TestSidebarBranchSingleClickLocatesAndDoubleClickCheckoutsHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	st.ActiveWorkspace.Set(&domain.Workspace{
		ID:   "ws-1",
		Name: "Default",
		Repos: []domain.RepoRef{
			{ID: "repo-1", WorkspaceID: "ws-1", Path: "/tmp/repo", Status: domain.RepoStatusActive},
		},
	})
	st.ActiveRepoID.Set("repo-1")

	rs := st.RepoState("repo-1")
	rs.ActiveTab.Set(state.TabChanges)
	rs.Branches.Set([]domain.BranchInfo{
		{Name: "main", Kind: domain.BranchKindLocal, IsCurrent: true, LastCommitSHA: "aaaa1111"},
		{Name: "feature/login", Kind: domain.BranchKindLocal, LastCommitSHA: "bbbb2222"},
	})
	rs.WorkingCopy.Set(domain.WorkingCopy{
		RepoID: "repo-1",
		Files:  []domain.FileChange{{Path: "README.md", Kind: domain.FileStatusKindModified}},
	})

	newBranchOpen := ui.NewSignal(false)
	newFromSHA := ui.NewSignal("")

	tt := ui.NewTester(func() {
		ui.Column().Children(func() {
			SidebarList(st, rs, newBranchOpen, newFromSHA)
		})
	}, 360, 480)
	t.Cleanup(tt.Close)

	// Single click selects branch and switches back to History view to locate commit
	if err := tt.Click("login"); err != nil {
		t.Fatalf("single click login branch: %v", err)
	}
	tt.Frame()
	if got := rs.SelectedBranchName.Peek(); got != "feature/login" {
		t.Fatalf("SelectedBranchName = %q, want feature/login", got)
	}
	if got := rs.ActiveTab.Peek(); got != state.TabHistory {
		t.Fatalf("ActiveTab = %q, want %q after single click", got, state.TabHistory)
	}
	if got := st.ActiveDialog.Peek(); got != state.DialogNone {
		t.Fatalf("ActiveDialog = %q, want none on single click", got)
	}

	// Double click current branch (main) does not trigger checkout confirmation
	mainRect, ok := tt.Find("main")
	if !ok {
		t.Fatal("expected main branch rect")
	}
	mainCenter := ui.Point{X: mainRect.X + mainRect.W/2, Y: mainRect.Y + mainRect.H/2}
	tt.ClickCount(mainCenter, 1)
	tt.ClickCount(mainCenter, 2)
	if got := st.ActiveDialog.Peek(); got != state.DialogNone {
		t.Fatalf("ActiveDialog = %q, want none when double clicking current branch", got)
	}

	// Double click non-current branch triggers guarded checkout (dirty working copy confirm dialog)
	loginRect, ok := tt.Find("login")
	if !ok {
		t.Fatal("expected login branch rect")
	}
	loginCenter := ui.Point{X: loginRect.X + loginRect.W/2, Y: loginRect.Y + loginRect.H/2}
	tt.ClickCount(loginCenter, 1)
	tt.ClickCount(loginCenter, 2)
	if got := st.ActiveDialog.Peek(); got != state.DialogConfirm {
		t.Fatalf("ActiveDialog = %q, want %q after double clicking non-current branch", got, state.DialogConfirm)
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestSidebarDeleteConfirmationMatchesBranchKindHeadless(t *testing.T) {
	for _, tc := range []struct {
		locale, branch, title, message string
		kind                           domain.BranchKind
	}{
		{"en", "local-topic", "Delete Branch", "Delete the local branch local-topic?", domain.BranchKindLocal},
		{"en", "origin/remote-topic", "Delete Remote Branch", `Delete remote branch "origin/remote-topic" from the remote. Local branches are not affected.`, domain.BranchKindRemote},
		{"zh-CN", "local-topic", "删除分支", "删除本地分支 local-topic？", domain.BranchKindLocal},
		{"zh-CN", "origin/remote-topic", "删除远程分支", "从远端删除远程分支“origin/remote-topic”。不影响本地分支。", domain.BranchKindRemote},
	} {
		t.Run(tc.locale+"/"+string(tc.kind), func(t *testing.T) {
			locale := i18n.NewCatalog(tc.locale)
			st := state.NewAppState(nil, locale, theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
			rs := st.RepoState("repo-1")
			rs.Branches.Set([]domain.BranchInfo{{Name: tc.branch, Kind: tc.kind}})
			newBranchOpen, newFromSHA := ui.NewSignal(false), ui.NewSignal("")
			tt := ui.NewTester(func() { SidebarList(st, rs, newBranchOpen, newFromSHA) }, 360, 480)
			t.Cleanup(tt.Close)
			row := tc.branch
			if tc.kind == domain.BranchKindRemote {
				if err := tt.Click(locale.T("commits.sync.remote")); err != nil {
					t.Fatalf("expand remote branches: %v", err)
				}
				row = "remote-topic"
			}
			if err := tt.RightClick(row); err != nil {
				t.Fatal(err)
			}
			if err := tt.ChooseMenuItem(locale.T("branches.delete") + "…"); err != nil {
				t.Fatal(err)
			}
			got := st.Confirm.Peek()
			if st.ActiveDialog.Peek() != state.DialogConfirm || got == nil || !got.Destructive {
				t.Fatal("expected a destructive confirmation dialog")
			}
			if got.Title != tc.title || got.Message != tc.message {
				t.Errorf("confirmation = %q / %q, want %q / %q", got.Title, got.Message, tc.title, tc.message)
			}
		})
	}
}

func TestDisclosureHeaderEdgeClicksAndTrailingIsolationHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	rs := st.RepoState("repo-1")
	rs.Tags.Set([]gitcli.TagInfo{{Name: "v1.0.0", TargetSHA: "aaaa1111bbbb2222"}})

	tt := ui.NewTester(func() {
		ui.Column().Children(func() {
			TagsSidebarSection(st, rs)
			StashesSidebarSection(st, rs)
			WorktreesSidebarSection(st, rs)
		})
	}, 320, 640)
	t.Cleanup(tt.Close)

	// 1. Expand Tags first (pushes Worktrees row downward, reproducing the reported sequence)
	if err := tt.Click("Tags"); err != nil {
		t.Fatalf("click Tags: %v", err)
	}
	tt.Frame()
	if !rs.TagsSectionOpen.Peek() || !tt.HasText("v1.0.0") {
		t.Fatalf("expected Tags expanded after single click, texts=%q", tt.Texts())
	}

	// 2. Click inside the top hover dead-zone of the Worktrees header (above the 14px text strip, within the 34px row)
	wtRect, ok := tt.Find("Worktrees")
	if !ok {
		t.Fatal("expected Worktrees header text rect")
	}
	tt.ClickAt(ui.Point{X: wtRect.X + wtRect.W/2, Y: wtRect.Y - 6})
	tt.Frame()
	if !rs.WorktreesSectionOpen.Peek() {
		t.Fatal("expected single click on upper hover band of Worktrees header to expand Worktrees")
	}

	// 3. Click inside the bottom hover band of the Worktrees header to collapse it in one click
	tt.ClickAt(ui.Point{X: wtRect.X + wtRect.W/2, Y: wtRect.Y + wtRect.H + 6})
	tt.Frame()
	if rs.WorktreesSectionOpen.Peek() {
		t.Fatal("expected single click on lower hover band of Worktrees header to collapse Worktrees")
	}

	// 4. Clicking the trailing "+" button on Worktrees opens DialogWorktrees without toggling WorktreesSectionOpen
	if err := tt.Click("Create Worktree"); err != nil {
		t.Fatalf("click Worktrees trailing '+' button: %v", err)
	}
	tt.Frame()
	if st.ActiveDialog.Peek() != state.DialogWorktrees {
		t.Fatalf("ActiveDialog = %q, want %q", st.ActiveDialog.Peek(), state.DialogWorktrees)
	}
	if rs.WorktreesSectionOpen.Peek() {
		t.Fatal("expected trailing '+' button click not to bubble and toggle WorktreesSectionOpen")
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestRepositoryContextBarRefreshPlacementAndLoadingHeadless(t *testing.T) {
	st := state.NewAppState(nil, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	st.ActiveWorkspace.Set(&domain.Workspace{
		ID:   "ws-1",
		Name: "Default",
		Repos: []domain.RepoRef{
			{ID: "repo-1", WorkspaceID: "ws-1", Path: "/tmp/repo", Status: domain.RepoStatusActive},
		},
	})
	st.ActiveRepoID.Set("repo-1")

	rs := st.RepoState("repo-1")
	rs.Branches.Set([]domain.BranchInfo{
		{Name: "main", Kind: domain.BranchKindLocal, IsCurrent: true, LastCommitSHA: "aaaa1111"},
	})

	tt := ui.NewTester(func() {
		RepositoryContextBar(st, rs)
	}, 960, 80)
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
	if branchRect.X+branchRect.W > refreshRect.X {
		t.Fatalf("expected Refresh right of branch picker: branch=%+v refresh=%+v", branchRect, refreshRect)
	}

	rs.Refreshing.Set(true)
	tt.Frame()
	if _, ok := tt.Find("Refresh"); !ok {
		t.Fatal("expected Refresh button mounted while refreshing")
	}
	if err := tt.Click("Refresh"); err != nil {
		t.Fatalf("click disabled Refresh: %v", err)
	}
	tt.Frame()

	rs.Refreshing.Set(false)
	tt.Frame()
	if _, ok := tt.Find("Refresh"); !ok {
		t.Fatal("expected Refresh button mounted after refresh completes")
	}

	if u := tt.Untracked(); len(u) > 0 {
		t.Errorf("untracked signal reads: %v", u)
	}
	if ow := tt.OwnedWrites(); len(ow) > 0 {
		t.Errorf("owned signal writes: %v", ow)
	}
}

func TestSyncMutualExclusionAndCancelSyncState(t *testing.T) {
	appCtx, err := app.NewAppContext(app.Options{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = appCtx.Close() })
	st := state.NewAppState(appCtx, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	st.SetPostFunc(func(fn func()) { fn() })
	st.ActiveWorkspace.Set(&domain.Workspace{
		ID:   "ws-1",
		Name: "Default",
		Repos: []domain.RepoRef{
			{ID: "repo-1", WorkspaceID: "ws-1", Path: "/tmp/repo", Status: domain.RepoStatusActive},
		},
	})
	st.ActiveRepoID.Set("repo-1")
	rs := st.RepoState("repo-1")

	// Start an in-flight shared sync task and verify CancelSync cancels it and clears SyncOp.
	started := make(chan struct{})
	canceled := make(chan struct{})
	var lateApplied atomic.Bool
	rs.SyncRunning.Set(true)
	rs.SyncOp.Set(state.SyncOpFetch)
	state.RunTask(st, syncTaskKey("repo-1"), func(ctx context.Context) (struct{}, error) {
		close(started)
		<-ctx.Done()
		close(canceled)
		return struct{}{}, ctx.Err()
	}, func(_ struct{}, _ error) {
		lateApplied.Store(true)
	})

	<-started
	// While SyncRunning is true, concurrent Fetch/PullWithOptions/PushWithOptions calls are ignored.
	Fetch(st)
	PullWithOptions(st, "origin", "main", false, false)
	PushWithOptions(st, "origin", "main", false, false)
	if rs.SyncOp.Peek() != state.SyncOpFetch || !rs.SyncRunning.Peek() {
		t.Fatalf("expected active fetch preserved under mutual exclusion, got running=%v op=%q", rs.SyncRunning.Peek(), rs.SyncOp.Peek())
	}

	CancelSync(st)
	if rs.SyncRunning.Peek() {
		t.Fatal("expected SyncRunning false after CancelSync")
	}
	if rs.SyncOp.Peek() != state.SyncOpNone {
		t.Fatalf("SyncOp = %q, want %q after CancelSync", rs.SyncOp.Peek(), state.SyncOpNone)
	}
	select {
	case <-canceled:
	case <-time.After(2 * time.Second):
		t.Fatal("expected CancelSync to cancel shared sync task")
	}
	time.Sleep(40 * time.Millisecond)
	if lateApplied.Load() {
		t.Fatal("expected canceled sync completion callback to be discarded")
	}
}
