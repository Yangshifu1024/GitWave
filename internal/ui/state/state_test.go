package state

import (
	"context"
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
