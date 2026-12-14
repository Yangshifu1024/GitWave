package branches

import (
	"context"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/storage"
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
			tt := ui.NewTester(func() { SidebarList(st, rs, newBranchOpen, newFromSHA) }, 480, 560)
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
			tt.Frame()

			if tc.kind == domain.BranchKindRemote {
				got := st.Confirm.Peek()
				if st.ActiveDialog.Peek() != state.DialogConfirm || got == nil || !got.Destructive {
					t.Fatal("expected a destructive confirmation dialog for remote branch")
				}
				if got.Title != tc.title || got.Message != tc.message {
					t.Errorf("confirmation = %q / %q, want %q / %q", got.Title, got.Message, tc.title, tc.message)
				}
				return
			}

			if st.ActiveDialog.Peek() != state.DialogNone || st.Confirm.Peek() != nil {
				t.Fatalf("expected dedicated local branch delete dialog instead of AlertDialog, active=%q", st.ActiveDialog.Peek())
			}
			for _, wantText := range []string{tc.title, tc.message, locale.T("branches.deleteDialog.forceDelete"), locale.T("branches.delete")} {
				if !tt.HasText(wantText) {
					t.Fatalf("expected text %q in local delete dialog, texts=%q", wantText, tt.Texts())
				}
			}
			if tt.HasText(locale.T("branches.deleteDialog.forceDeleteWarning")) {
				t.Fatalf("did not expect force warning before checking force delete, texts=%q", tt.Texts())
			}
			if tt.HasExactText(locale.T("branches.deleteDialog.forceDeleteConfirm")) {
				t.Fatalf("did not expect Force Delete confirm label before checking force delete, texts=%q", tt.Texts())
			}

			if err := tt.Click(locale.T("branches.deleteDialog.forceDelete")); err != nil {
				t.Fatalf("click force delete checkbox: %v", err)
			}
			tt.Frame()
			if !tt.HasText(locale.T("branches.deleteDialog.forceDeleteWarning")) {
				t.Fatalf("expected force warning after checking force delete, texts=%q", tt.Texts())
			}
			if !tt.HasExactText(locale.T("branches.deleteDialog.forceDeleteConfirm")) {
				t.Fatalf("expected Force Delete button label after checking force delete, texts=%q", tt.Texts())
			}
			if u := tt.Untracked(); len(u) > 0 {
				t.Errorf("untracked signal reads: %v", u)
			}
			if ow := tt.OwnedWrites(); len(ow) > 0 {
				t.Errorf("owned signal writes: %v", ow)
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

func TestResolveCorrespondingRemoteBranch(t *testing.T) {
	strPtr := func(v string) *string { return &v }
	remotes := []gitcli.RemoteInfo{{Name: "origin"}, {Name: "fork"}, {Name: "corp/origin"}}

	t.Run("prefers existing configured upstream even when differently named", func(t *testing.T) {
		all := []domain.BranchInfo{
			{Name: "topic", Kind: domain.BranchKindLocal, Upstream: strPtr("fork/custom")},
			{Name: "origin/topic", Kind: domain.BranchKindRemote},
			{Name: "fork/custom", Kind: domain.BranchKindRemote},
		}
		got, ok := resolveCorrespondingRemoteBranch(all[0], all, remotes)
		if !ok || got.FullName != "fork/custom" || got.Remote != "fork" || got.BranchName != "custom" {
			t.Fatalf("got %+v ok=%v, want fork/custom", got, ok)
		}
	})

	t.Run("falls back to origin when upstream is gone", func(t *testing.T) {
		all := []domain.BranchInfo{
			{Name: "topic", Kind: domain.BranchKindLocal, Upstream: strPtr("fork/deleted")},
			{Name: "origin/topic", Kind: domain.BranchKindRemote},
			{Name: "fork/topic", Kind: domain.BranchKindRemote},
		}
		got, ok := resolveCorrespondingRemoteBranch(all[0], all, remotes)
		if !ok || got.FullName != "origin/topic" || got.Remote != "origin" || got.BranchName != "topic" {
			t.Fatalf("got %+v ok=%v, want origin/topic", got, ok)
		}
	})

	t.Run("matches single non-origin remote branch", func(t *testing.T) {
		all := []domain.BranchInfo{
			{Name: "topic", Kind: domain.BranchKindLocal},
			{Name: "fork/topic", Kind: domain.BranchKindRemote},
		}
		got, ok := resolveCorrespondingRemoteBranch(all[0], all, remotes)
		if !ok || got.FullName != "fork/topic" || got.Remote != "fork" || got.BranchName != "topic" {
			t.Fatalf("got %+v ok=%v, want fork/topic", got, ok)
		}
	})

	t.Run("returns false when multiple non-origin remotes match ambiguously", func(t *testing.T) {
		all := []domain.BranchInfo{
			{Name: "topic", Kind: domain.BranchKindLocal},
			{Name: "fork/topic", Kind: domain.BranchKindRemote},
			{Name: "corp/origin/topic", Kind: domain.BranchKindRemote},
		}
		if got, ok := resolveCorrespondingRemoteBranch(all[0], all, remotes); ok {
			t.Fatalf("expected ambiguous match to return false, got %+v", got)
		}
	})

	t.Run("supports remote names containing slash", func(t *testing.T) {
		all := []domain.BranchInfo{
			{Name: "feat/x", Kind: domain.BranchKindLocal},
			{Name: "corp/origin/feat/x", Kind: domain.BranchKindRemote},
		}
		got, ok := resolveCorrespondingRemoteBranch(all[0], all, remotes)
		if !ok || got.FullName != "corp/origin/feat/x" || got.Remote != "corp/origin" || got.BranchName != "feat/x" {
			t.Fatalf("got %+v ok=%v, want corp/origin + feat/x", got, ok)
		}
	})
}

func TestLocalBranchDeleteForceAndRemoteIntegrationHeadless(t *testing.T) {
	runGit := func(t *testing.T, dir string, args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v in %s: %v\n%s", args, dir, err, out)
		}
		return strings.TrimSpace(string(out))
	}
	refExists := func(dir, ref string) bool {
		cmd := exec.Command("git", "-C", dir, "show-ref", "--verify", "--quiet", ref)
		return cmd.Run() == nil
	}

	remoteDir := filepath.Join(t.TempDir(), "remote.git")
	runGit(t, filepath.Dir(remoteDir), "init", "--bare", remoteDir)

	workDir := filepath.Join(t.TempDir(), "repo")
	runGit(t, filepath.Dir(workDir), "init", "-b", "main", workDir)
	runGit(t, workDir, "config", "user.name", "Tester")
	runGit(t, workDir, "config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(workDir, "README.md"), []byte("init\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGit(t, workDir, "add", "README.md")
	runGit(t, workDir, "commit", "-m", "initial commit")
	runGit(t, workDir, "remote", "add", "origin", remoteDir)
	runGit(t, workDir, "push", "-u", "origin", "main")

	createUnmergedBranch := func(name string, push, extraLocalCommit bool) {
		t.Helper()
		runGit(t, workDir, "checkout", "-b", name, "main")
		file := strings.ReplaceAll(name, "/", "_") + ".txt"
		if err := os.WriteFile(filepath.Join(workDir, file), []byte(name+"\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		runGit(t, workDir, "add", file)
		runGit(t, workDir, "commit", "-m", "commit on "+name)
		if push {
			runGit(t, workDir, "push", "-u", "origin", name)
		}
		if extraLocalCommit {
			if err := os.WriteFile(filepath.Join(workDir, file), []byte(name+"\nextra\n"), 0o644); err != nil {
				t.Fatal(err)
			}
			runGit(t, workDir, "add", file)
			runGit(t, workDir, "commit", "-m", "unpushed commit on "+name)
		}
		runGit(t, workDir, "checkout", "main")
	}

	createUnmergedBranch("feature/unmerged", false, false)
	createUnmergedBranch("feature/both-force", true, true)
	createUnmergedBranch("feature/both-fallback", true, true)
	createUnmergedBranch("feature/remote-fail", true, true)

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

	ctx := context.Background()
	ws, err := appCtx.CreateWorkspace(ctx, "Test")
	if err != nil {
		t.Fatal(err)
	}
	repos, err := appCtx.AddLocalRepos(ctx, ws.ID, []string{workDir})
	if err != nil || len(repos) == 0 {
		t.Fatalf("AddLocalRepos: %v", err)
	}
	ws.Repos = repos

	doneCh := make(chan struct{})
	t.Cleanup(func() { close(doneCh) })

	locale := i18n.NewCatalog("en")
	st := state.NewAppState(appCtx, locale, theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	posted := make(chan func(), 64)
	st.SetPostFunc(func(fn func()) {
		select {
		case posted <- fn:
		case <-doneCh:
		}
	})
	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(repos[0].ID)

	rs := st.RepoState(repos[0].ID)
	branches, err := appCtx.ListBranches(ctx, ws.ID, repos[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	remotes, err := appCtx.ListRemotes(ctx, ws.ID, repos[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	rs.Branches.Set(branches)
	rs.Remotes.Set(remotes)

	newBranchOpen, newFromSHA := ui.NewSignal(false), ui.NewSignal("")
	tt := ui.NewTester(func() { SidebarList(st, rs, newBranchOpen, newFromSHA) }, 520, 640)
	t.Cleanup(tt.Close)

	drainPosted := func() {
		for {
			select {
			case fn := <-posted:
				fn()
				tt.Frame()
			default:
				return
			}
		}
	}
	waitFor := func(desc string, cond func() bool) {
		t.Helper()
		deadline := time.Now().Add(25 * time.Second)
		for time.Now().Before(deadline) {
			drainPosted()
			tt.Frame()
			if cond() {
				return
			}
			time.Sleep(15 * time.Millisecond)
		}
		t.Fatalf("timed out waiting for %s (pending=%d, refreshing=%v, errorBanner=%q, status=%q, texts=%q)",
			desc, st.PendingMutations(repos[0].ID), rs.Refreshing.Peek(), st.ErrorBanner.Peek(), st.StatusText.Peek(), tt.Texts())
	}
	waitSettled := func(desc string, cond func() bool) {
		t.Helper()
		waitFor(desc, func() bool {
			return st.PendingMutations(repos[0].ID) == 0 && !rs.Refreshing.Peek() && cond()
		})
	}

	// 1. Unmerged branch with force unchecked -> secondary AlertDialog confirmation -> force deletes local branch.
	if err := tt.RightClick("unmerged"); err != nil {
		t.Fatal(err)
	}
	if err := tt.ChooseMenuItem("Delete…"); err != nil {
		t.Fatal(err)
	}
	tt.Frame()
	if tt.HasText("Also delete corresponding remote branch") {
		t.Fatal("did not expect remote branch checkbox when no remote branch exists")
	}
	st.StatusText.Set("")
	st.ErrorBanner.Set("")
	if err := tt.Click("Delete"); err != nil {
		t.Fatalf("click Delete: %v", err)
	}
	waitSettled("unmerged secondary confirm", func() bool {
		return st.ActiveDialog.Peek() == state.DialogConfirm && st.Confirm.Peek() != nil
	})
	if st.ErrorBanner.Peek() != "" {
		t.Fatalf("expected no error banner on unmerged branch prompt, got %q", st.ErrorBanner.Peek())
	}
	confirmReq := st.Confirm.Peek()
	if !confirmReq.Destructive || confirmReq.Title != locale.T("branches.deleteDialog.unmergedTitle") {
		t.Fatalf("unexpected confirm dialog: %+v", confirmReq)
	}
	st.Confirm.Set(nil)
	st.CloseDialog()
	st.StatusText.Set("")
	st.ErrorBanner.Set("")
	confirmReq.OnConfirm()
	waitSettled("feature/unmerged deleted locally", func() bool {
		return !refExists(workDir, "refs/heads/feature/unmerged") && st.StatusText.Peek() != ""
	})
	if st.ErrorBanner.Peek() != "" {
		t.Fatalf("unexpected error banner after step 1 delete: %q", st.ErrorBanner.Peek())
	}

	// 2. Unmerged branch with force checked + also delete remote checked -> deletes both local and remote.
	if err := tt.RightClick("both-force"); err != nil {
		t.Fatal(err)
	}
	if err := tt.ChooseMenuItem("Delete…"); err != nil {
		t.Fatal(err)
	}
	tt.Frame()
	if err := tt.Click(locale.T("branches.deleteDialog.forceDelete")); err != nil {
		t.Fatalf("check force delete: %v", err)
	}
	remoteLabel := locale.T("branches.deleteDialog.alsoDeleteRemoteTarget", i18n.P("remote", "origin/feature/both-force"))
	if err := tt.Click(remoteLabel); err != nil {
		t.Fatalf("check also delete remote %q: %v", remoteLabel, err)
	}
	tt.Frame()
	st.StatusText.Set("")
	st.ErrorBanner.Set("")
	if err := tt.Click(locale.T("branches.deleteDialog.forceDeleteConfirm")); err != nil {
		t.Fatalf("click Force Delete: %v", err)
	}
	waitSettled("feature/both-force deleted locally and remotely", func() bool {
		return !refExists(workDir, "refs/heads/feature/both-force") &&
			!refExists(remoteDir, "refs/heads/feature/both-force") &&
			st.StatusText.Peek() != ""
	})
	if st.ErrorBanner.Peek() != "" {
		t.Fatalf("unexpected error banner after step 2 delete: %q", st.ErrorBanner.Peek())
	}

	// 3. Unmerged branch with force unchecked + also delete remote checked ->
	// first attempt fails locally and keeps remote intact, secondary confirm mentions remote, confirming deletes both.
	if err := tt.RightClick("both-fallback"); err != nil {
		t.Fatal(err)
	}
	if err := tt.ChooseMenuItem("Delete…"); err != nil {
		t.Fatal(err)
	}
	tt.Frame()
	remoteFallbackLabel := locale.T("branches.deleteDialog.alsoDeleteRemoteTarget", i18n.P("remote", "origin/feature/both-fallback"))
	if err := tt.Click(remoteFallbackLabel); err != nil {
		t.Fatalf("check also delete remote %q: %v", remoteFallbackLabel, err)
	}
	tt.Frame()
	st.StatusText.Set("")
	st.ErrorBanner.Set("")
	if err := tt.Click("Delete"); err != nil {
		t.Fatalf("click Delete: %v", err)
	}
	waitSettled("unmerged secondary confirm with remote", func() bool {
		return st.ActiveDialog.Peek() == state.DialogConfirm && st.Confirm.Peek() != nil
	})
	if st.ErrorBanner.Peek() != "" {
		t.Fatalf("expected no error banner, got %q", st.ErrorBanner.Peek())
	}
	if !refExists(remoteDir, "refs/heads/feature/both-fallback") {
		t.Fatal("expected remote branch to remain intact before secondary confirm")
	}
	confirmWithRemote := st.Confirm.Peek()
	if !strings.Contains(confirmWithRemote.Message, "origin/feature/both-fallback") {
		t.Fatalf("expected secondary confirm message to mention remote branch, got %q", confirmWithRemote.Message)
	}
	st.Confirm.Set(nil)
	st.CloseDialog()
	st.StatusText.Set("")
	st.ErrorBanner.Set("")
	confirmWithRemote.OnConfirm()
	waitSettled("feature/both-fallback deleted locally and remotely", func() bool {
		return !refExists(workDir, "refs/heads/feature/both-fallback") &&
			!refExists(remoteDir, "refs/heads/feature/both-fallback") &&
			st.StatusText.Peek() != ""
	})
	if st.ErrorBanner.Peek() != "" {
		t.Fatalf("unexpected error banner after step 3 delete: %q", st.ErrorBanner.Peek())
	}

	// 4. Local force delete succeeds while remote delete fails -> local branch is deleted and partial failure is reported.
	runGit(t, workDir, "remote", "set-url", "origin", filepath.Join(t.TempDir(), "missing-remote.git"))
	if err := tt.RightClick("remote-fail"); err != nil {
		t.Fatal(err)
	}
	if err := tt.ChooseMenuItem("Delete…"); err != nil {
		t.Fatal(err)
	}
	tt.Frame()
	if err := tt.Click(locale.T("branches.deleteDialog.forceDelete")); err != nil {
		t.Fatalf("check force delete: %v", err)
	}
	remoteFailLabel := locale.T("branches.deleteDialog.alsoDeleteRemoteTarget", i18n.P("remote", "origin/feature/remote-fail"))
	if err := tt.Click(remoteFailLabel); err != nil {
		t.Fatalf("check also delete remote %q: %v", remoteFailLabel, err)
	}
	tt.Frame()
	st.StatusText.Set("")
	st.ErrorBanner.Set("")
	if err := tt.Click(locale.T("branches.deleteDialog.forceDeleteConfirm")); err != nil {
		t.Fatalf("click Force Delete: %v", err)
	}
	waitSettled("partial failure error banner", func() bool {
		return !refExists(workDir, "refs/heads/feature/remote-fail") && st.ErrorBanner.Peek() != ""
	})
	if !strings.Contains(st.ErrorBanner.Peek(), "feature/remote-fail") {
		t.Fatalf("expected partial failure banner to name local branch, got %q", st.ErrorBanner.Peek())
	}
}

func TestRapidConsecutiveBranchDeletesDoNotLeakConfigLock(t *testing.T) {
	runGit := func(t *testing.T, dir string, args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v in %s: %v\n%s", args, dir, err, out)
		}
		return strings.TrimSpace(string(out))
	}
	refExists := func(dir, ref string) bool {
		cmd := exec.Command("git", "-C", dir, "show-ref", "--verify", "--quiet", ref)
		return cmd.Run() == nil
	}

	remoteDir := filepath.Join(t.TempDir(), "remote.git")
	runGit(t, filepath.Dir(remoteDir), "init", "--bare", remoteDir)

	workDir := filepath.Join(t.TempDir(), "repo")
	runGit(t, filepath.Dir(workDir), "init", "-b", "main", workDir)
	runGit(t, workDir, "config", "user.name", "Tester")
	runGit(t, workDir, "config", "user.email", "test@example.com")
	if err := os.WriteFile(filepath.Join(workDir, "README.md"), []byte("init\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGit(t, workDir, "add", "README.md")
	runGit(t, workDir, "commit", "-m", "initial commit")
	runGit(t, workDir, "remote", "add", "origin", remoteDir)
	runGit(t, workDir, "push", "-u", "origin", "main")

	createBranch := func(name string, push bool) {
		t.Helper()
		runGit(t, workDir, "checkout", "-b", name, "main")
		file := strings.ReplaceAll(name, "/", "_") + ".txt"
		if err := os.WriteFile(filepath.Join(workDir, file), []byte(name+"\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		runGit(t, workDir, "add", file)
		runGit(t, workDir, "commit", "-m", "commit on "+name)
		if push {
			runGit(t, workDir, "push", "-u", "origin", name)
			if err := os.WriteFile(filepath.Join(workDir, file), []byte(name+"\nextra\n"), 0o644); err != nil {
				t.Fatal(err)
			}
			runGit(t, workDir, "add", file)
			runGit(t, workDir, "commit", "-m", "extra commit on "+name)
		}
		runGit(t, workDir, "checkout", "main")
	}

	createBranch("feature/rapid-1", false)
	createBranch("feature/rapid-2", true)
	createBranch("feature/rapid-3", true)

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

	doneCh := make(chan struct{})
	t.Cleanup(func() { close(doneCh) })

	ctx := context.Background()
	ws, err := appCtx.CreateWorkspace(ctx, "Test")
	if err != nil {
		t.Fatal(err)
	}
	repos, err := appCtx.AddLocalRepos(ctx, ws.ID, []string{workDir})
	if err != nil || len(repos) == 0 {
		t.Fatalf("AddLocalRepos: %v", err)
	}
	ws.Repos = repos

	st := state.NewAppState(appCtx, i18n.NewCatalog("en"), theme.NewStore(theme.StyleDefault, theme.ModeSystem, "", "", 13, 12))
	posted := make(chan func(), 64)
	st.SetPostFunc(func(fn func()) {
		select {
		case posted <- fn:
		case <-doneCh:
		}
	})
	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(repos[0].ID)

	rs := st.RepoState(repos[0].ID)
	branches, err := appCtx.ListBranches(ctx, ws.ID, repos[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	remotes, err := appCtx.ListRemotes(ctx, ws.ID, repos[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	rs.Branches.Set(branches)
	rs.Remotes.Set(remotes)

	// Trigger 3 consecutive branch deletes back-to-back without waiting between them.
	deleteBranchForRepo(st, ws.ID, repos[0].ID, domain.BranchInfo{Name: "feature/rapid-1", Kind: domain.BranchKindLocal}, true, nil)
	deleteBranchForRepo(st, ws.ID, repos[0].ID, domain.BranchInfo{Name: "feature/rapid-2", Kind: domain.BranchKindLocal}, true, &remoteBranchTarget{
		FullName:   "origin/feature/rapid-2",
		Remote:     "origin",
		BranchName: "feature/rapid-2",
	})
	deleteBranchForRepo(st, ws.ID, repos[0].ID, domain.BranchInfo{Name: "feature/rapid-3", Kind: domain.BranchKindLocal}, true, &remoteBranchTarget{
		FullName:   "origin/feature/rapid-3",
		Remote:     "origin",
		BranchName: "feature/rapid-3",
	})

	if got := st.PendingMutations(repos[0].ID); got != 3 {
		t.Fatalf("PendingMutations = %d, want 3", got)
	}

	drainPosted := func() {
		for {
			select {
			case fn := <-posted:
				fn()
			default:
				return
			}
		}
	}
	deadline := time.Now().Add(25 * time.Second)
	for time.Now().Before(deadline) {
		drainPosted()
		if st.PendingMutations(repos[0].ID) == 0 && !rs.Refreshing.Peek() {
			break
		}
		time.Sleep(15 * time.Millisecond)
	}
	drainPosted()
	if st.PendingMutations(repos[0].ID) != 0 || rs.Refreshing.Peek() {
		t.Fatalf("timed out waiting for rapid deletes to settle (pending=%d, refreshing=%v, errorBanner=%q)",
			st.PendingMutations(repos[0].ID), rs.Refreshing.Peek(), st.ErrorBanner.Peek())
	}
	if st.ErrorBanner.Peek() != "" {
		t.Fatalf("unexpected error banner after rapid branch deletes: %q", st.ErrorBanner.Peek())
	}

	for _, br := range []string{"feature/rapid-1", "feature/rapid-2", "feature/rapid-3"} {
		if refExists(workDir, "refs/heads/"+br) {
			t.Fatalf("expected local branch %s to be deleted", br)
		}
		for _, b := range rs.Branches.Peek() {
			if b.Kind == domain.BranchKindLocal && b.Name == br {
				t.Fatalf("expected UI branch list to remove %s after refresh", br)
			}
		}
	}
	for _, br := range []string{"feature/rapid-2", "feature/rapid-3"} {
		if refExists(remoteDir, "refs/heads/"+br) {
			t.Fatalf("expected remote branch %s to be deleted", br)
		}
	}
	if _, err := os.Stat(filepath.Join(workDir, ".git", "config.lock")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("expected no stale .git/config.lock, got err=%v", err)
	}

	// Verify git config locking remains healthy after rapid consecutive deletes.
	runGit(t, workDir, "remote", "set-url", "origin", filepath.Join(t.TempDir(), "next-remote.git"))
}
