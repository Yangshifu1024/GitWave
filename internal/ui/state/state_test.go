package state

import (
	"context"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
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

func TestRepoRefreshCoalescesBurstAndKeepsTrailingRefresh(t *testing.T) {
	rs := NewRepoUIState("repo")
	if !rs.requestRefresh() || !rs.Refreshing.Peek() {
		t.Fatal("first refresh did not start")
	}
	for range 20 {
		if rs.requestRefresh() {
			t.Fatal("overlapping refresh started")
		}
	}
	if !rs.finishRefresh() {
		t.Fatal("lost trailing request")
	}
	if !rs.requestRefresh() || rs.finishRefresh() || rs.Refreshing.Peek() {
		t.Fatal("unexpected trailing refresh")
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

	t.Run("details leave queued commit result intact", func(t *testing.T) {
		var applied bool
		RunTask(st, "commit:"+rs.RepoID, func(context.Context) (string, error) { return "completed", nil }, func(string, error) { applied = true })
		// Hold pending callbacks so selection races with delivery of the write result.
		st.SelectCommit(ws.ID, rs.RepoID, rs.Commits.Peek()[0].SHA)
		deadline := time.After(3 * time.Second)
		for !applied {
			select {
			case fn := <-postCh:
				fn()
			case <-deadline:
				t.Fatal("selecting history suppressed the commit callback")
			}
		}
	})

	// Re-entrant refresh mid-flight should settle cleanly back to false.
	st.RefreshActiveRepo()
	st.RefreshActiveRepo()
	if !rs.Refreshing.Peek() {
		t.Fatal("expected Refreshing true after re-entrant RefreshActiveRepo")
	}
	pumpUntilIdle(rs)
}

func TestAppCloseCancelsUIWorkAndSkipsPostedCompletion(t *testing.T) {
	a, err := app.NewAppContext(app.Options{})
	if err != nil {
		t.Fatal(err)
	}
	st := NewAppState(a, nil, nil)
	posted := make(chan func(), 1)
	st.SetPostFunc(func(fn func()) { posted <- fn })
	started := make(chan struct{})
	cancelled := make(chan struct{})
	RunTask(st, "shutdown", func(ctx context.Context) (int, error) {
		close(started)
		<-ctx.Done()
		close(cancelled)
		return 0, ctx.Err()
	}, func(int, error) { t.Error("applied result after shutdown") })
	<-started
	RunTask(st, "queued", func(context.Context) (int, error) { return 1, nil }, func(int, error) { t.Error("applied queued result after shutdown") })
	queued := <-posted
	if err := a.Close(); err != nil {
		t.Fatal(err)
	}
	queued()
	select {
	case <-cancelled:
	case <-time.After(2 * time.Second):
		t.Fatal("UI work did not stop")
	}
}

func TestSavePreferenceReportsStorageFailure(t *testing.T) {
	db, err := storage.OpenInMemory()
	if err != nil {
		t.Fatal(err)
	}
	a, err := app.NewAppContext(app.Options{Settings: storage.NewSQLiteAppSettingsRepo(db)})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = a.Close() })
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	st := NewAppState(a, nil, nil)
	st.SavePreference("test-key", true)
	if st.ErrorBanner.Peek() == "" {
		t.Fatal("failed preference save was hidden")
	}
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

func TestReadWorktreeOrBlobEnforcesMaxBytes(t *testing.T) {
	outsideDir := t.TempDir()
	outsideFile := filepath.Join(outsideDir, "secret.webp")
	if err := os.WriteFile(outsideFile, []byte("secret"), 0o644); err != nil {
		t.Fatal(err)
	}

	repoDir := filepath.Join(t.TempDir(), "repo")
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
	runGit("init", "-b", "main")
	if err := os.WriteFile(filepath.Join(repoDir, "small.bin"), make([]byte, 16), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(repoDir, "exact.bin"), make([]byte, 64), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(repoDir, "big.bin"), make([]byte, 65), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(repoDir, "committed_big.bin"), make([]byte, 128), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(repoDir, "dir.webp"), 0o755); err != nil {
		t.Fatal(err)
	}
	runGit("add", "small.bin", "committed_big.bin")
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
	ws, err := appCtx.CreateWorkspace(ctx, "Bounds")
	if err != nil {
		t.Fatal(err)
	}
	repos, err := appCtx.AddLocalRepos(ctx, ws.ID, []string{repoDir})
	if err != nil || len(repos) == 0 {
		t.Fatalf("AddLocalRepos failed: %v", err)
	}
	st := NewAppState(appCtx, nil, nil)

	if _, err := (*AppState)(nil).ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "WORKDIR", "small.bin", 64); err == nil {
		t.Fatal("expected error on nil AppState")
	}
	if _, err := NewAppState(nil, nil, nil).ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "WORKDIR", "small.bin", 64); err == nil {
		t.Fatal("expected error on nil Ctx")
	}

	got, err := st.ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "WORKDIR", "small.bin", 64)
	if err != nil || len(got) != 16 {
		t.Fatalf("expected 16 bytes for small.bin, got len=%d err=%v", len(got), err)
	}
	gotExact, err := st.ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "WORKDIR", "exact.bin", 64)
	if err != nil || len(gotExact) != 64 {
		t.Fatalf("expected 64 bytes for exact.bin, got len=%d err=%v", len(gotExact), err)
	}
	if _, err := st.ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "WORKDIR", "big.bin", 64); !IsFileTooLarge(err) {
		t.Fatalf("expected IsFileTooLarge(err) for big.bin, got %v", err)
	}
	if _, err := st.ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "HEAD", "committed_big.bin", 64); !IsFileTooLarge(err) {
		t.Fatalf("expected IsFileTooLarge(err) for committed_big.bin, got %v", err)
	}

	for _, badPath := range []string{
		"../secret.webp",
		outsideFile,
		"/etc/passwd",
		"dir.webp",
	} {
		if data, err := st.ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "WORKDIR", badPath, 64); err == nil {
			t.Fatalf("expected error reading %q, got %d bytes", badPath, len(data))
		}
	}

	t.Run("symlinks", func(t *testing.T) {
		if err := os.Symlink(outsideFile, filepath.Join(repoDir, "link_out.webp")); err != nil {
			if runtime.GOOS == "windows" {
				t.Skipf("symlinks unavailable on Windows: %v", err)
			}
			t.Fatal(err)
		}
		if err := os.Symlink("small.bin", filepath.Join(repoDir, "link_in.webp")); err != nil {
			if runtime.GOOS == "windows" {
				t.Skipf("symlinks unavailable on Windows: %v", err)
			}
			t.Fatal(err)
		}
		for _, sym := range []string{"link_out.webp", "link_in.webp"} {
			if data, err := st.ReadWorktreeOrBlob(ctx, ws.ID, repos[0].ID, "WORKDIR", sym, 64); err == nil {
				t.Fatalf("expected error reading symlink %q, got %d bytes", sym, len(data))
			}
		}
	})
}

func TestRunMutationSerializesWithoutCancelingPrevious(t *testing.T) {
	st := NewAppState(nil, nil, nil)
	posted := make(chan func(), 16)
	st.SetPostFunc(func(fn func()) { posted <- fn })

	started1 := make(chan struct{})
	release1 := make(chan struct{})
	started2 := make(chan struct{})
	startedOtherRepo := make(chan struct{})
	var canceled1 atomic.Bool

	var mu sync.Mutex
	var workOrder []string
	var applyOrder []string

	RunMutation(st, "repo-1", func(ctx context.Context) (string, error) {
		close(started1)
		<-release1
		if ctx.Err() != nil {
			canceled1.Store(true)
		}
		mu.Lock()
		workOrder = append(workOrder, "work1")
		mu.Unlock()
		return "first", ctx.Err()
	}, func(val string, err error) {
		if err != nil || val != "first" {
			t.Errorf("first apply got (%q, %v)", val, err)
		}
		mu.Lock()
		applyOrder = append(applyOrder, "apply1")
		mu.Unlock()
	})

	<-started1

	RunMutation(st, "repo-1", func(ctx context.Context) (string, error) {
		close(started2)
		mu.Lock()
		workOrder = append(workOrder, "work2")
		mu.Unlock()
		return "second", ctx.Err()
	}, func(val string, err error) {
		if err != nil || val != "second" {
			t.Errorf("second apply got (%q, %v)", val, err)
		}
		mu.Lock()
		applyOrder = append(applyOrder, "apply2")
		mu.Unlock()
	})

	if got := st.PendingMutations("repo-1"); got != 2 {
		t.Fatalf("PendingMutations(repo-1) = %d, want 2", got)
	}

	// Second mutation on the same scope must wait for the first to finish.
	select {
	case <-started2:
		t.Fatal("expected second mutation on same repo scope to wait in FIFO queue")
	case <-time.After(40 * time.Millisecond):
	}

	// A different scope must run concurrently without waiting for repo-1.
	RunMutation(st, "repo-2", func(context.Context) (string, error) {
		close(startedOtherRepo)
		return "other", nil
	}, nil)

	select {
	case <-startedOtherRepo:
	case <-time.After(2 * time.Second):
		t.Fatal("expected mutation on independent repo scope to run concurrently")
	}

	close(release1)

	select {
	case <-started2:
	case <-time.After(2 * time.Second):
		t.Fatal("expected second mutation to start after first finished")
	}

	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		for {
			select {
			case fn := <-posted:
				fn()
			default:
				goto checkIdle
			}
		}
	checkIdle:
		if st.PendingMutations("repo-1") == 0 && st.PendingMutations("repo-2") == 0 {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}

	if canceled1.Load() {
		t.Fatal("expected first mutation context not to be canceled by queued second mutation")
	}
	if st.PendingMutations("repo-1") != 0 || st.PendingMutations("repo-2") != 0 {
		t.Fatalf("expected all mutations cleared, got repo-1=%d repo-2=%d",
			st.PendingMutations("repo-1"), st.PendingMutations("repo-2"))
	}

	mu.Lock()
	defer mu.Unlock()
	if len(workOrder) != 2 || workOrder[0] != "work1" || workOrder[1] != "work2" {
		t.Fatalf("unexpected work order: %v", workOrder)
	}
	if len(applyOrder) != 2 || applyOrder[0] != "apply1" || applyOrder[1] != "apply2" {
		t.Fatalf("unexpected apply order: %v", applyOrder)
	}
}

func TestRunMutationCancelsOnAppShutdown(t *testing.T) {
	a, err := app.NewAppContext(app.Options{})
	if err != nil {
		t.Fatal(err)
	}
	st := NewAppState(a, nil, nil)
	posted := make(chan func(), 8)
	st.SetPostFunc(func(fn func()) { posted <- fn })

	started1 := make(chan struct{})
	canceled1 := make(chan struct{})
	var work2Ran atomic.Bool
	var apply1Ran atomic.Bool
	var apply2Ran atomic.Bool

	RunMutation(st, "repo-1", func(ctx context.Context) (int, error) {
		close(started1)
		<-ctx.Done()
		close(canceled1)
		return 0, ctx.Err()
	}, func(int, error) {
		apply1Ran.Store(true)
	})
	<-started1

	RunMutation(st, "repo-1", func(context.Context) (int, error) {
		work2Ran.Store(true)
		return 1, nil
	}, func(int, error) {
		apply2Ran.Store(true)
	})

	if got := st.PendingMutations("repo-1"); got != 2 {
		t.Fatalf("PendingMutations = %d, want 2", got)
	}

	if err := a.Close(); err != nil {
		t.Fatal(err)
	}

	select {
	case <-canceled1:
	case <-time.After(2 * time.Second):
		t.Fatal("expected in-flight RunMutation to cancel on app shutdown")
	}

	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if st.PendingMutations("repo-1") == 0 {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if got := st.PendingMutations("repo-1"); got != 0 {
		t.Fatalf("expected PendingMutations to drain to 0 after shutdown, got %d", got)
	}
	if work2Ran.Load() || apply1Ran.Load() || apply2Ran.Load() {
		t.Fatalf("unexpected work/apply after shutdown (work2=%v apply1=%v apply2=%v)",
			work2Ran.Load(), apply1Ran.Load(), apply2Ran.Load())
	}
}

func TestRunMutationErrorContinuesQueueAndShutdownSkipsPostedApply(t *testing.T) {
	if got := (*AppState)(nil).PendingMutations("repo-nil"); got != 0 {
		t.Fatalf("nil PendingMutations = %d, want 0", got)
	}
	RunMutation[int](nil, "repo-nil", func(context.Context) (int, error) { return 1, nil }, nil)

	a, err := app.NewAppContext(app.Options{})
	if err != nil {
		t.Fatal(err)
	}
	st := NewAppState(a, nil, nil)
	posted := make(chan func(), 8)
	st.SetPostFunc(func(fn func()) { posted <- fn })

	RunMutation[int](st, "repo-err", nil, nil)
	if got := st.PendingMutations("repo-err"); got != 0 {
		t.Fatalf("PendingMutations after nil work = %d, want 0", got)
	}

	wantErr := errors.New("boom")
	var gotErr error
	var secondRan atomic.Bool
	done2 := make(chan struct{})

	RunMutation(st, "repo-err", func(context.Context) (int, error) {
		return 0, wantErr
	}, func(_ int, err error) {
		gotErr = err
	})
	RunMutation(st, "repo-err", func(context.Context) (int, error) {
		secondRan.Store(true)
		return 42, nil
	}, func(val int, err error) {
		if err != nil || val != 42 {
			t.Errorf("second mutation got (%d, %v)", val, err)
		}
		close(done2)
	})

	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		select {
		case fn := <-posted:
			fn()
		default:
			if st.PendingMutations("repo-err") == 0 {
				goto afterErrQueue
			}
			time.Sleep(10 * time.Millisecond)
		}
	}
afterErrQueue:
	if !errors.Is(gotErr, wantErr) {
		t.Fatalf("first apply err = %v, want %v", gotErr, wantErr)
	}
	if !secondRan.Load() || st.PendingMutations("repo-err") != 0 {
		t.Fatalf("expected queue to continue after error and clear pending (secondRan=%v, pending=%d)",
			secondRan.Load(), st.PendingMutations("repo-err"))
	}
	<-done2

	var postedApplied atomic.Bool
	RunMutation(st, "repo-post", func(context.Context) (int, error) {
		return 7, nil
	}, func(int, error) {
		postedApplied.Store(true)
	})

	var queuedFn func()
	select {
	case queuedFn = <-posted:
	case <-time.After(2 * time.Second):
		t.Fatal("timed out waiting for posted apply closure")
	}

	if err := a.Close(); err != nil {
		t.Fatal(err)
	}
	queuedFn()

	if postedApplied.Load() {
		t.Fatal("expected posted apply closure to skip after app shutdown")
	}
	if got := st.PendingMutations("repo-post"); got != 0 {
		t.Fatalf("PendingMutations after skipped posted apply = %d, want 0", got)
	}

	var lateWorkRan atomic.Bool
	RunMutation(st, "repo-post", func(context.Context) (int, error) {
		lateWorkRan.Store(true)
		return 1, nil
	}, func(int, error) {
		postedApplied.Store(true)
	})
	if lateWorkRan.Load() || postedApplied.Load() || st.PendingMutations("repo-post") != 0 {
		t.Fatal("expected RunMutation after shutdown to be a no-op")
	}
}

func TestLayoutStateSidebarReposPctAndFilterReset(t *testing.T) {
	layout := NewLayoutState()
	if got := layout.SidebarReposPct.Peek(); got != 38 {
		t.Fatalf("default SidebarReposPct = %v, want 38", got)
	}
	var ratios domain.LayoutRatios
	ratios.Set(domain.DividerSidebarRepos, 0.62)
	layout.Restore(ratios)
	if got := layout.SidebarReposPct.Peek(); got != 62 {
		t.Fatalf("restored SidebarReposPct = %v, want 62", got)
	}
	layout.SidebarReposPct.Set(99)
	got := layout.ToRatios().Get(domain.DividerSidebarRepos)
	if got != 0.75 {
		t.Fatalf("clamped SidebarRepos ratio = %v, want 0.75", got)
	}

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
	wsLarge, err := appCtx.CreateWorkspace(ctx, "Large")
	if err != nil {
		t.Fatal(err)
	}
	wsSmall, err := appCtx.CreateWorkspace(ctx, "Small")
	if err != nil {
		t.Fatal(err)
	}

	makeRepoDirs := func(prefix string, n int) []string {
		base := t.TempDir()
		dirs := make([]string, 0, n)
		for i := range n {
			dir := filepath.Join(base, prefix+"-"+string(rune('a'+i)))
			if err := os.MkdirAll(dir, 0o755); err != nil {
				t.Fatal(err)
			}
			runGitInit := exec.Command("git", "init", dir)
			if out, err := runGitInit.CombinedOutput(); err != nil {
				t.Fatalf("git init %s: %v\n%s", dir, err, string(out))
			}
			dirs = append(dirs, dir)
		}
		return dirs
	}

	largeRepos, err := appCtx.AddLocalRepos(ctx, wsLarge.ID, makeRepoDirs("svc", 6))
	if err != nil || len(largeRepos) != 6 {
		t.Fatalf("add large repos: len=%d err=%v", len(largeRepos), err)
	}
	smallRepos, err := appCtx.AddLocalRepos(ctx, wsSmall.ID, makeRepoDirs("tiny", 2))
	if err != nil || len(smallRepos) != 2 {
		t.Fatalf("add small repos: len=%d err=%v", len(smallRepos), err)
	}

	st := NewAppState(appCtx, nil, nil)
	posted := make(chan func(), 64)
	st.SetPostFunc(func(fn func()) { posted <- fn })

	waitFor := func(cond func() bool, msg string) {
		t.Helper()
		deadline := time.Now().Add(5 * time.Second)
		for time.Now().Before(deadline) {
			select {
			case fn := <-posted:
				fn()
			default:
				if cond() {
					return
				}
				time.Sleep(10 * time.Millisecond)
			}
		}
		t.Fatalf("timed out waiting: %s", msg)
	}

	st.SelectWorkspaceRepo(wsLarge.ID, largeRepos[4].ID)
	waitFor(func() bool {
		ws := st.ActiveWorkspace.Peek()
		return ws != nil && ws.ID == wsLarge.ID && st.ActiveRepoID.Peek() == largeRepos[4].ID
	}, "large workspace with preferred repo")

	// Reloading the same large workspace preserves an active filter.
	st.SidebarRepoFilter.Set("svc")
	st.SelectWorkspaceRepo(wsLarge.ID, largeRepos[5].ID)
	waitFor(func() bool {
		return st.ActiveRepoID.Peek() == largeRepos[5].ID
	}, "preferred repo in same workspace")
	if got := st.SidebarRepoFilter.Peek(); got != "svc" {
		t.Fatalf("expected filter preserved when reloading large workspace, got %q", got)
	}

	wsLarge2, err := appCtx.CreateWorkspace(ctx, "Large 2")
	if err != nil {
		t.Fatal(err)
	}
	largeRepos2, err := appCtx.AddLocalRepos(ctx, wsLarge2.ID, makeRepoDirs("api", 6))
	if err != nil || len(largeRepos2) != 6 {
		t.Fatalf("add large repos 2: len=%d err=%v", len(largeRepos2), err)
	}

	// Switching between two large workspaces (>= threshold) clears the filter.
	st.SidebarRepoFilter.Set("svc")
	st.SelectWorkspace(wsLarge2.ID)
	waitFor(func() bool {
		ws := st.ActiveWorkspace.Peek()
		return ws != nil && ws.ID == wsLarge2.ID
	}, "switch to second large workspace")
	if got := st.SidebarRepoFilter.Peek(); got != "" {
		t.Fatalf("expected filter cleared on large->large workspace switch, got %q", got)
	}

	// Selecting a large workspace when ActiveWorkspace was nil (e.g. after delete) clears stale filter.
	st.ActiveWorkspace.Set(nil)
	st.SidebarRepoFilter.Set("stale")
	st.SelectWorkspace(wsLarge.ID)
	waitFor(func() bool {
		ws := st.ActiveWorkspace.Peek()
		return ws != nil && ws.ID == wsLarge.ID
	}, "switch from nil to large workspace")
	if got := st.SidebarRepoFilter.Peek(); got != "" {
		t.Fatalf("expected filter cleared on nil->large workspace switch, got %q", got)
	}

	// Switching to a small workspace (< threshold) clears the filter.
	st.SidebarRepoFilter.Set("svc")
	st.SelectWorkspace(wsSmall.ID)
	waitFor(func() bool {
		ws := st.ActiveWorkspace.Peek()
		return ws != nil && ws.ID == wsSmall.ID
	}, "switch to small workspace")
	if got := st.SidebarRepoFilter.Peek(); got != "" {
		t.Fatalf("expected filter cleared on workspace switch, got %q", got)
	}

	// Reloading a small workspace with a filter set manually also clears it.
	st.SidebarRepoFilter.Set("tiny")
	st.SelectWorkspace(wsSmall.ID)
	waitFor(func() bool {
		return st.SidebarRepoFilter.Peek() == ""
	}, "filter cleared when reloading small workspace")
}
