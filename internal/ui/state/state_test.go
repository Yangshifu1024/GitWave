package state

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/storage"
)

func TestRepoUIStateIsolationAndTaskGeneration(t *testing.T) {
	st := NewAppState(nil, nil, nil)

	r1 := st.RepoState("repo-1")
	r2 := st.RepoState("repo-2")
	r1.CommitSubject.Set("feat: wip repo 1")
	r1.SelectedFile.Set("main.go")
	r2.CommitSubject.Set("fix: wip repo 2")
	r2.ActiveTab.Set(TabChanges)

	if st.RepoState("repo-1").CommitSubject.Peek() != "feat: wip repo 1" {
		t.Fatal("repo-1 draft lost")
	}
	if st.RepoState("repo-2").ActiveTab.Peek() != TabChanges || st.RepoState("repo-1").ActiveTab.Peek() != TabHistory {
		t.Fatal("repo tab state leaked across repos")
	}

	var mu sync.Mutex
	applied := make([]string, 0)
	st.SetPostFunc(func(fn func()) { fn() })

	gate := make(chan struct{})
	done1 := make(chan struct{})
	done2 := make(chan struct{})

	RunTask(st, "diff", func(context.Context) (string, error) {
		<-gate
		return "stale-1", nil
	}, func(val string, _ error) {
		mu.Lock()
		applied = append(applied, val)
		mu.Unlock()
		close(done1)
	})

	RunTask(st, "diff", func(context.Context) (string, error) {
		return "fresh-2", nil
	}, func(val string, _ error) {
		mu.Lock()
		applied = append(applied, val)
		mu.Unlock()
		close(done2)
	})

	<-done2
	close(gate)
	select {
	case <-done1:
		t.Fatal("stale generation 1 should have been discarded")
	case <-time.After(60 * time.Millisecond):
	}

	mu.Lock()
	defer mu.Unlock()
	if len(applied) != 1 || applied[0] != "fresh-2" {
		t.Fatalf("applied = %v, want [fresh-2]", applied)
	}
}

func TestStateEqualityHelpers(t *testing.T) {
	strPtr := func(s string) *string { return &s }
	u32Ptr := func(v uint32) *uint32 { return &v }
	boolPtr := func(b bool) *bool { return &b }
	now := time.Unix(1700000000, 123).UTC()

	makePreview := func() *gitcli.DiffPreview {
		counts := [2]uint32{3, 1}
		return &gitcli.DiffPreview{
			Diff: gitcli.DiffSummary{
				TotalAdditions: 3,
				TotalDeletions: 1,
				Files: []domain.FileDiff{
					{
						Path:      "a.go",
						OldSHA:    strPtr("111"),
						NewSHA:    strPtr("222"),
						Additions: 3,
						Deletions: 1,
						Staged:    boolPtr(false),
						Hunks: []domain.DiffHunk{
							{
								OldStart: 1, OldLines: 2, NewStart: 1, NewLines: 4,
								Lines: []domain.DiffLine{
									{Kind: domain.DiffLineContext, Content: "package main", OldLineNo: u32Ptr(1), NewLineNo: u32Ptr(1)},
									{Kind: domain.DiffLineRemoved, Content: "old()", OldLineNo: u32Ptr(2)},
									{Kind: domain.DiffLineAdded, Content: "new()", NewLineNo: u32Ptr(2)},
								},
							},
						},
					},
				},
			},
			SelectedLineCounts:      &counts,
			SelectedWorktreeModTime: now,
			SelectedWorktreeSize:    42,
		}
	}

	p1 := makePreview()
	p2 := makePreview()
	if !sameDiffPreview(p1, p2) {
		t.Fatal("expected distinct pointers with identical DiffPreview content to be equal")
	}
	if !SameDiffSummary(p1.Diff, p2.Diff) {
		t.Fatal("expected SameDiffSummary true for identical copies")
	}
	if sameDiffPreview(p1, nil) || sameDiffPreview(nil, p2) || !sameDiffPreview(nil, nil) {
		t.Fatal("unexpected nil handling in sameDiffPreview")
	}

	pDiffLine := makePreview()
	pDiffLine.Diff.Files[0].Hunks[0].Lines[2].Content = "changed()"
	if sameDiffPreview(p1, pDiffLine) || SameDiffSummary(p1.Diff, pDiffLine.Diff) {
		t.Fatal("expected content diff to invalidate sameDiffPreview / SameDiffSummary")
	}

	pDiffLineNo := makePreview()
	pDiffLineNo.Diff.Files[0].Hunks[0].Lines[0].OldLineNo = u32Ptr(99)
	if sameDiffPreview(p1, pDiffLineNo) {
		t.Fatal("expected line number diff to invalidate sameDiffPreview")
	}

	pTrunc := makePreview()
	pTrunc.Truncated = true
	if sameDiffPreview(p1, pTrunc) {
		t.Fatal("expected Truncated flag difference to invalidate sameDiffPreview")
	}

	pTooLarge := makePreview()
	pTooLarge.TooLarge = true
	if sameDiffPreview(p1, pTooLarge) {
		t.Fatal("expected TooLarge flag difference to invalidate sameDiffPreview")
	}

	wc1 := domain.WorkingCopy{
		RepoID:      "r1",
		Branch:      "main",
		Upstream:    strPtr("origin/main"),
		SHA:         "abc",
		HeadMessage: strPtr("init"),
		Ahead:       1,
		Files: []domain.FileChange{
			{Path: "b.go", OldPath: strPtr("a.go"), Kind: domain.FileStatusKindRenamed, Staged: true, Additions: 2, Deletions: 1},
		},
	}
	wc2 := domain.WorkingCopy{
		RepoID:      "r1",
		Branch:      "main",
		Upstream:    strPtr("origin/main"),
		SHA:         "abc",
		HeadMessage: strPtr("init"),
		Ahead:       1,
		Files: []domain.FileChange{
			{Path: "b.go", OldPath: strPtr("a.go"), Kind: domain.FileStatusKindRenamed, Staged: true, Additions: 2, Deletions: 1},
		},
	}
	if !sameWorkingCopy(wc1, wc2) {
		t.Fatal("expected identical WorkingCopy structs to be equal")
	}
	wc2.Files[0].OldPath = strPtr("other.go")
	if sameWorkingCopy(wc1, wc2) {
		t.Fatal("expected WorkingCopy.Files OldPath diff to be detected")
	}

	b1 := domain.BranchInfo{Name: "main", Kind: domain.BranchKindLocal, IsCurrent: true, Upstream: strPtr("origin/main"), LastCommitSHA: "abc"}
	b2 := domain.BranchInfo{Name: "main", Kind: domain.BranchKindLocal, IsCurrent: true, Upstream: strPtr("origin/main"), LastCommitSHA: "abc"}
	if !sameBranchInfo(b1, b2) {
		t.Fatal("expected identical BranchInfo structs to be equal")
	}
	b2.Upstream = nil
	if sameBranchInfo(b1, b2) {
		t.Fatal("expected BranchInfo Upstream nil diff to be detected")
	}

	w1 := domain.WorktreeInfo{Name: "wt", Path: "/tmp/wt", Branch: strPtr("feat")}
	w2 := domain.WorktreeInfo{Name: "wt", Path: "/tmp/wt", Branch: strPtr("feat")}
	if !sameWorktreeInfo(w1, w2) {
		t.Fatal("expected identical WorktreeInfo structs to be equal")
	}
	w2.Branch = strPtr("other")
	if sameWorktreeInfo(w1, w2) {
		t.Fatal("expected WorktreeInfo Branch diff to be detected")
	}

	c1 := domain.CommitSummary{
		SHA:     "deadbeef",
		Author:  "Alice",
		Parents: []string{"p1", "p2"},
		Refs:    []domain.CommitRef{{Name: "main", Kind: domain.CommitRefLocalBranch}},
	}
	c2 := domain.CommitSummary{
		SHA:     "deadbeef",
		Author:  "Alice",
		Parents: []string{"p1", "p2"},
		Refs:    []domain.CommitRef{{Name: "main", Kind: domain.CommitRefLocalBranch}},
	}
	if !sameCommitSummary(c1, c2) {
		t.Fatal("expected identical CommitSummary structs to be equal")
	}
	c2.Refs = []domain.CommitRef{{Name: "dev", Kind: domain.CommitRefLocalBranch}}
	if sameCommitSummary(c1, c2) {
		t.Fatal("expected CommitSummary Refs diff to be detected")
	}
}

func TestRunTaskCancelsPreviousInFlightRequest(t *testing.T) {
	st := NewAppState(nil, nil, nil)
	st.SetPostFunc(func(fn func()) { fn() })

	started1 := make(chan struct{})
	canceled1 := make(chan struct{})
	done2 := make(chan struct{})

	RunTask(st, "repo-load", func(ctx context.Context) (string, error) {
		close(started1)
		<-ctx.Done()
		close(canceled1)
		return "stale", ctx.Err()
	}, nil)

	<-started1

	RunTask(st, "repo-load", func(ctx context.Context) (string, error) {
		return "fresh", nil
	}, func(val string, err error) {
		if err != nil || val != "fresh" {
			t.Errorf("fresh task got (%q, %v)", val, err)
		}
		close(done2)
	})

	select {
	case <-canceled1:
	case <-time.After(2 * time.Second):
		t.Fatal("expected in-flight first task context to be canceled by second RunTask with same key")
	}
	<-done2
}

func TestRepoRefreshLoadingLifecycle(t *testing.T) {
	st := NewAppState(nil, nil, nil)
	rs := st.RepoState("repo-1")

	if rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing initially false")
	}

	// Standalone part updates outside RefreshActiveRepo must not flip Refreshing to true.
	rs.setRefreshPart("wc", true)
	if rs.Refreshing.Peek() {
		t.Fatal("standalone setRefreshPart(true) should not set Refreshing")
	}
	rs.setRefreshPart("wc", false)
	if rs.Refreshing.Peek() {
		t.Fatal("standalone setRefreshPart(false) should keep Refreshing false")
	}

	// Full refresh batch keeps Refreshing true until all three parts finish.
	rs.beginRefresh()
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing true after beginRefresh")
	}
	rs.setRefreshPart("wc", false)
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing still true while res and history are loading")
	}
	rs.setRefreshPart("res", false)
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing still true while history is loading")
	}

	// Re-entering beginRefresh mid-flight resets all parts and stays true until all three finish.
	rs.beginRefresh()
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing true after re-entrant beginRefresh")
	}
	rs.setRefreshPart("history", false)
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing still true after only history finished in second batch")
	}
	rs.setRefreshPart("wc", false)
	rs.setRefreshPart("res", false)
	if rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing false once all parts in batch finish")
	}
}

func TestCancelTaskInvalidatesInFlightCallback(t *testing.T) {
	st := NewAppState(nil, nil, nil)
	st.SetPostFunc(func(fn func()) { fn() })

	started := make(chan struct{})
	canceled := make(chan struct{})
	var applied atomic.Bool

	RunTask(st, "sync:repo-1", func(ctx context.Context) (string, error) {
		close(started)
		<-ctx.Done()
		close(canceled)
		return "", ctx.Err()
	}, func(_ string, _ error) {
		applied.Store(true)
	})

	<-started
	st.CancelTask("sync:repo-1")

	select {
	case <-canceled:
	case <-time.After(2 * time.Second):
		t.Fatal("expected CancelTask to cancel in-flight context")
	}
	time.Sleep(40 * time.Millisecond)
	if applied.Load() {
		t.Fatal("expected canceled task completion callback to be discarded")
	}
}

func TestRefreshActiveRepoAsyncLifecycle(t *testing.T) {
	repoDir := filepath.Join(t.TempDir(), "sample-repo")
	if err := os.MkdirAll(repoDir, 0o755); err != nil {
		t.Fatal(err)
	}
	runGit := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = repoDir
		cmd.Env = append(os.Environ(),
			"GIT_AUTHOR_NAME=Tester",
			"GIT_AUTHOR_EMAIL=tester@example.com",
			"GIT_COMMITTER_NAME=Tester",
			"GIT_COMMITTER_EMAIL=tester@example.com",
		)
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v failed: %v\n%s", args, err, string(out))
		}
	}
	runGit("init")
	if err := os.WriteFile(filepath.Join(repoDir, "README.md"), []byte("# Hi\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	runGit("add", "README.md")
	runGit("commit", "-m", "init")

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
	ws, err := appCtx.CreateWorkspace(ctx, "Test WS")
	if err != nil {
		t.Fatal(err)
	}
	repos, err := appCtx.AddLocalRepos(ctx, ws.ID, []string{repoDir})
	if err != nil || len(repos) == 0 {
		t.Fatalf("AddLocalRepos failed: %v", err)
	}
	ws.Repos = repos

	st := NewAppState(appCtx, nil, nil)
	postCh := make(chan func(), 64)
	doneCh := make(chan struct{})
	defer close(doneCh)
	st.SetPostFunc(func(fn func()) {
		select {
		case postCh <- fn:
		case <-doneCh:
		}
	})
	pumpUntilIdle := func(rs *RepoUIState) {
		t.Helper()
		deadline := time.After(5 * time.Second)
		for rs.Refreshing.Peek() {
			select {
			case fn := <-postCh:
				fn()
			case <-deadline:
				t.Fatal("timed out waiting for RefreshActiveRepo to complete")
			}
		}
	}

	st.ActiveWorkspace.Set(&ws)
	st.ActiveRepoID.Set(repos[0].ID)
	rs := st.RepoState(repos[0].ID)

	st.RefreshActiveRepo()
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing true immediately after RefreshActiveRepo")
	}
	pumpUntilIdle(rs)
	if len(rs.Commits.Peek()) == 0 {
		t.Fatal("expected commits loaded after RefreshActiveRepo")
	}

	// Re-entrant refresh mid-flight should settle cleanly back to false.
	st.RefreshActiveRepo()
	st.RefreshActiveRepo()
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing true after re-entrant RefreshActiveRepo")
	}
	pumpUntilIdle(rs)
}

func TestRetiredTaskKeysCannotReviveQueuedCallbacks(t *testing.T) {
	st := NewAppState(nil, nil, nil)
	queued := make(chan func(), 1)
	st.SetPostFunc(func(fn func()) { queued <- fn })
	run := func(apply func(int, error)) func() {
		RunTask(st, "temporary", func(context.Context) (int, error) { return 1, nil }, apply)
		return <-queued
	}
	stale := run(func(int, error) { t.Fatal("applied stale result") })
	st.CancelTask("temporary")
	applied := false
	current := run(func(int, error) { applied = true })
	stale()
	current()
	if !applied || len(st.gens) != 0 || len(st.cancels) != 0 {
		t.Fatal("new task lost or task keys retained")
	}
}
