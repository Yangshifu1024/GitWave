package gitcli_test

import (
	"bytes"
	"context"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func assertErrCode(t *testing.T, err error, want string) {
	t.Helper()
	if err == nil {
		t.Fatalf("expected error code %q, got nil", want)
	}
	var appErr *domain.AppError
	if !errors.As(err, &appErr) {
		t.Fatalf("expected *domain.AppError (%s), got %T (%v)", want, err, err)
	}
	if appErr.Code != want {
		t.Fatalf("error code = %q, want %q (msg=%q)", appErr.Code, want, appErr.Message)
	}
}

// ─── L1/L2 Tests (FakeRunner & Pure Logic) ────────────────────────────────────

func TestParseAndCheckGitVersion(t *testing.T) {
	cases := []struct {
		raw   string
		want  string
		valid bool
	}{
		{"git version 2.54.0 (Apple Git-157)", "2.54.0", true},
		{"git version 2.47.1.windows.1", "2.47.1", true},
		{"git version 2.32.0", "2.32.0", true},
		{"git version 2.31.9", "2.31.9", false},
	}
	for _, tc := range cases {
		ver, err := gitcli.ParseGitVersion(tc.raw)
		if err != nil {
			t.Fatalf("ParseGitVersion(%q): %v", tc.raw, err)
		}
		if ver.String() != tc.want {
			t.Fatalf("got %s, want %s", ver.String(), tc.want)
		}
		if ver.AtLeast(gitcli.MinGitVersion) != tc.valid {
			t.Fatalf("AtLeast mismatch for %s", tc.raw)
		}
	}

	fake := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{Stdout: []byte("git version 2.25.1\n"), ExitCode: 0},
	})
	_, err := gitcli.CheckGitVersion(context.Background(), fake, "git")
	assertErrCode(t, err, errcodes.GitVersionUnsupported)

	missingRunner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Err: errors.New("executable file not found"),
	})
	_, err = gitcli.CheckGitVersion(context.Background(), missingRunner, "git")
	assertErrCode(t, err, errcodes.GitBinaryMissing)
}

func TestClassifyGitErrorMappings(t *testing.T) {
	assertErrCode(t, gitcli.ClassifyGitError("push", oscommands.Result{}, context.DeadlineExceeded), errcodes.GitSyncTimeout)
	assertErrCode(t, gitcli.ClassifyGitError("push", oscommands.Result{}, context.Canceled), errcodes.GitSyncCancelled)

	cases := []struct {
		op     string
		stderr string
		want   string
	}{
		{"commit", "fatal: Unable to create '/repo/.git/index.lock': File exists.", errcodes.GitIndexLocked},
		{"status", "fatal: not a git repository (or any of the parent directories): .git", errcodes.GitNotARepo},
		{"push", " ! [rejected] main -> main (stale info)", errcodes.GitPushLeaseStale},
		{"push", " ! [rejected] main -> main (non-fast-forward)", errcodes.GitPushNonFastForward},
		{"fetch", "fatal: Authentication failed for 'https://example.com/a.git/'", errcodes.GitFetchAuthFailed},
		{"push", "Permission denied (publickey).", errcodes.GitPushAuthFailed},
		{"commit", "nothing to commit, working tree clean", errcodes.GitNothingToCommit},
		{"diff", "fatal: bad revision 'nope'", errcodes.GitCannotResolveRef},
		{"branch", "error: the branch 'feature/x' is not fully merged.", errcodes.GitBranchDeleteNotMerged},
	}
	for _, tc := range cases {
		err := gitcli.ClassifyGitError(tc.op, oscommands.Result{
			ExitCode: 128,
			Stderr:   []byte(tc.stderr),
		}, nil)
		assertErrCode(t, err, tc.want)
	}
	notMergedErr := gitcli.ClassifyGitError("branch", oscommands.Result{
		ExitCode: 1,
		Stderr:   []byte("error: The branch 'topic/unmerged' is not fully merged."),
	}, nil)
	assertErrCode(t, notMergedErr, errcodes.GitBranchDeleteNotMerged)
	if !strings.Contains(notMergedErr.Error(), "topic/unmerged") {
		t.Fatalf("expected branch name in error, got %v", notMergedErr)
	}
	unicodeNotMergedErr := gitcli.ClassifyGitError("branch", oscommands.Result{
		ExitCode: 1,
		Stderr:   []byte("error: The branch 'feat/İ-demo' is not fully merged.\nhint: If you are sure you want to delete it, run 'git branch -D feat/İ-demo'."),
	}, nil)
	assertErrCode(t, unicodeNotMergedErr, errcodes.GitBranchDeleteNotMerged)
	if !strings.Contains(unicodeNotMergedErr.Error(), "feat/İ-demo") {
		t.Fatalf("expected unicode branch name preserved cleanly, got %v", unicodeNotMergedErr)
	}
}

func TestRepoLockerConcurrencyAndIndexLockRetry(t *testing.T) {
	locker := gitcli.NewRepoLocker()
	var activeReaders atomic.Int32
	var maxConcurrentReaders atomic.Int32
	var wg sync.WaitGroup

	for range 4 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			_ = locker.WithReadLock(context.Background(), "/repo/.git", func() error {
				cur := activeReaders.Add(1)
				for {
					prev := maxConcurrentReaders.Load()
					if cur <= prev || maxConcurrentReaders.CompareAndSwap(prev, cur) {
						break
					}
				}
				time.Sleep(30 * time.Millisecond)
				activeReaders.Add(-1)
				return nil
			})
		}()
	}
	wg.Wait()
	if maxConcurrentReaders.Load() < 2 {
		t.Fatalf("expected concurrent readers, max=%d", maxConcurrentReaders.Load())
	}

	// Test index.lock retry succeeds on 3rd attempt via FakeRunner.
	var attempts atomic.Int32
	fake := oscommands.NewFakeRunner(
		oscommands.ScriptedResponse{
			Match: func(s oscommands.CmdSpec) bool { return attempts.Add(1) <= 2 },
			Result: oscommands.Result{
				ExitCode: 128,
				Stderr:   []byte("fatal: Unable to create '/repo/.git/index.lock': File exists."),
			},
		},
		oscommands.ScriptedResponse{
			Result: oscommands.Result{ExitCode: 0},
		},
	)
	client, err := gitcli.NewClient(gitcli.ClientOptions{Runner: fake})
	if err != nil {
		t.Fatalf("NewClient: %v", err)
	}
	defer func() { _ = client.Close() }()

	res, err := client.RunWrite(context.Background(), "/repo", "add", "a.txt")
	if err != nil || res.ExitCode != 0 {
		t.Fatalf("RunWrite retry failed: res=%+v err=%v", res, err)
	}
	if attempts.Load() != 3 {
		t.Fatalf("expected 3 attempts, got %d", attempts.Load())
	}

	// Exhaust retries -> GitIndexLocked.
	alwaysLocked := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			ExitCode: 128,
			Stderr:   []byte("fatal: Unable to create '/repo/.git/index.lock': File exists."),
		},
	})
	client2, _ := gitcli.NewClient(gitcli.ClientOptions{Runner: alwaysLocked})
	defer func() { _ = client2.Close() }()
	_, err = client2.RunWrite(context.Background(), "/repo", "add", "a.txt")
	assertErrCode(t, err, errcodes.GitIndexLocked)
}

func TestWorktreeGuardRejectsEscapes(t *testing.T) {
	for _, bad := range []string{"", "../secret", "a/../../b", "/etc/passwd", `\abs`, `C:evil`, "a\x00b"} {
		err := gitcli.RejectEscapingSyntax(bad)
		assertErrCode(t, err, errcodes.GitPathEscapesWorktree)
	}
	if err := gitcli.RejectEscapingSyntax("src/[a]/file.go"); err != nil {
		t.Fatalf("valid relative path rejected: %v", err)
	}
}

// ─── L3 Real Git Integration Tests ────────────────────────────────────────────

func runRawGit(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %v failed in %s: %v\n%s", args, dir, err, out)
	}
	return strings.TrimSpace(string(out))
}

func initTestRepo(t *testing.T) (string, *gitcli.GitClient) {
	t.Helper()
	dir := t.TempDir()
	runRawGit(t, dir, "init", "-b", "main")
	runRawGit(t, dir, "config", "user.name", "Test User")
	runRawGit(t, dir, "config", "user.email", "test@example.com")
	runRawGit(t, dir, "config", "core.autocrlf", "false")
	runRawGit(t, dir, "config", "commit.gpgsign", "false")

	client, err := gitcli.NewClient(gitcli.ClientOptions{})
	if err != nil {
		t.Fatalf("NewClient: %v", err)
	}
	t.Cleanup(func() { _ = client.Close() })
	return dir, client
}

func TestCatFilePoolBatchCheckReadAndLimits(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	// Text with multiple newlines + binary blob with NUL bytes
	if err := os.WriteFile(filepath.Join(dir, "hello.txt"), []byte("line1\nline2\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	binData := []byte{0x89, 0x50, 0x4e, 0x47, 0x00, 0x0a, 0xff, 0x00}
	if err := os.WriteFile(filepath.Join(dir, "blob.bin"), binData, 0o644); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, dir, "add", "-A")
	runRawGit(t, dir, "commit", "-m", "initial")

	data, found, err := client.ReadFileAt(ctx, dir, "HEAD", "hello.txt", 1024)
	if err != nil || !found || string(data) != "line1\nline2\n" {
		t.Fatalf("ReadFileAt hello.txt = (%q, %v, %v)", data, found, err)
	}

	gotBin, found, err := client.ReadFileAt(ctx, dir, "HEAD", "blob.bin", 1024)
	if err != nil || !found || !bytes.Equal(gotBin, binData) {
		t.Fatalf("ReadFileAt blob.bin = (%x, %v, %v)", gotBin, found, err)
	}

	_, found, err = client.ReadFileAt(ctx, dir, "HEAD", "missing.txt", 1024)
	if err != nil || found {
		t.Fatalf("expected missing=false, got found=%v err=%v", found, err)
	}

	// Size limit rejection
	_, _, err = client.ReadFileAt(ctx, dir, "HEAD", "hello.txt", 4)
	if err == nil {
		t.Fatal("expected size limit error")
	}

	// Pool survives subsequent reads after limit rejection
	data2, found, err := client.ReadFileAt(ctx, dir, "HEAD", "hello.txt", 1024)
	if err != nil || !found || string(data2) != "line1\nline2\n" {
		t.Fatalf("ReadFileAt after limit error failed: (%q, %v, %v)", data2, found, err)
	}
}

func TestWorkingCopyLifecycleUnbornBracketAndDiscard(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	// Unborn status
	if err := os.WriteFile(filepath.Join(dir, "[a].txt"), []byte("hello\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "中文.txt"), []byte("你好\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	wc, err := client.Status(ctx, dir, "repo-1")
	if err != nil {
		t.Fatalf("Status unborn: %v", err)
	}
	if wc.Branch != "main" || wc.SHA != "" || wc.HeadMessage != nil || len(wc.Files) != 2 {
		t.Fatalf("unexpected unborn status: %+v", wc)
	}

	// Stage & unstage on unborn repo
	if err := client.StagePaths(ctx, dir, []string{"[a].txt", "中文.txt"}); err != nil {
		t.Fatalf("StagePaths unborn: %v", err)
	}
	if err := client.UnstagePaths(ctx, dir, []string{"[a].txt"}); err != nil {
		t.Fatalf("UnstagePaths unborn: %v", err)
	}
	wc, _ = client.Status(ctx, dir, "repo-1")
	if len(wc.Files) != 2 {
		t.Fatalf("expected 2 files after unstage, got %+v", wc.Files)
	}

	// Commit staged中文.txt
	sha, err := client.Commit(ctx, dir, "feat: initial中文")
	if err != nil || sha == "" {
		t.Fatalf("Commit unborn: sha=%q err=%v", sha, err)
	}

	// StageAll, LineCounts, DiscardWorktreeChanges, IgnorePath
	if err := os.WriteFile(filepath.Join(dir, "中文.txt"), []byte("你好\n世界\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	wc, _ = client.Status(ctx, dir, "repo-1")
	counts, err := client.LineCounts(ctx, dir, wc.Files)
	if err != nil {
		t.Fatalf("LineCounts: %v", err)
	}
	if got := counts[gitcli.LineCountKey{Staged: false, Path: "中文.txt"}]; got != [2]uint32{1, 0} {
		t.Fatalf("LineCounts = %v, want [1 0]", got)
	}

	// Discard both tracked modification and untracked [a].txt
	if err := client.DiscardWorktreeChanges(ctx, dir, []string{"中文.txt", "[a].txt"}); err != nil {
		t.Fatalf("DiscardWorktreeChanges: %v", err)
	}
	if _, statErr := os.Stat(filepath.Join(dir, "[a].txt")); !os.IsNotExist(statErr) {
		t.Fatal("expected untracked [a].txt to be deleted on discard")
	}
	if err := client.EnsureClean(ctx, dir); err != nil {
		t.Fatalf("expected clean repo after discard: %v", err)
	}

	// IgnorePath idempotency
	if err := client.IgnorePath(ctx, dir, "*.log"); err != nil {
		t.Fatalf("IgnorePath 1: %v", err)
	}
	if err := client.IgnorePath(ctx, dir, "*.log"); err != nil {
		t.Fatalf("IgnorePath 2: %v", err)
	}
	gi, _ := os.ReadFile(filepath.Join(dir, ".gitignore"))
	if strings.Count(string(gi), "*.log") != 1 {
		t.Fatalf("IgnorePath not idempotent: %q", string(gi))
	}
}

func TestPartialStagingEndToEnd(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	filePath := filepath.Join(dir, "app.txt")
	if err := os.WriteFile(filePath, []byte("one\ntwo\nthree\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	_ = client.StageAll(ctx, dir)
	_, err := client.Commit(ctx, dir, "base")
	if err != nil {
		t.Fatal(err)
	}

	// Modify two lines in one hunk
	if err := os.WriteFile(filePath, []byte("one_mod\ntwo\nthree_mod\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	prev, err := client.PreviewPartial(ctx, dir, "app.txt", false)
	if err != nil {
		t.Fatalf("PreviewPartial: %v", err)
	}
	if len(prev.Hunks) != 1 {
		t.Fatalf("expected 1 hunk, got %d", len(prev.Hunks))
	}
	// Hunk[0]: 0=@@, 1=-one, 2=+one_mod, 3=' two', 4=-three, 5=+three_mod
	// Stage only lines 1 (-one) and 2 (+one_mod).
	if err := client.ApplyPartial(ctx, dir, "app.txt", false, patch.Selection{
		Token: prev.Token,
		Hunk:  0,
		Lines: []int{1, 2},
	}); err != nil {
		t.Fatalf("ApplyPartial stage: %v", err)
	}

	// Verify index now has "one_mod\ntwo\nthree\n"
	stagedBytes, found, err := client.ReadFileAt(ctx, dir, "", "app.txt", 1024)
	if err != nil || !found || string(stagedBytes) != "one_mod\ntwo\nthree\n" {
		t.Fatalf("unexpected staged content: (%q, %v, %v)", stagedBytes, found, err)
	}

	// Reusing old token must fail with GitPartialUnavailable
	err = client.ApplyPartial(ctx, dir, "app.txt", false, patch.Selection{
		Token: prev.Token,
		Hunk:  0,
		Lines: []int{1, 2},
	})
	assertErrCode(t, err, errcodes.GitPartialUnavailable)

	// Unstage the staged line partially
	stagedPrev, err := client.PreviewPartial(ctx, dir, "app.txt", true)
	if err != nil {
		t.Fatalf("PreviewPartial staged: %v", err)
	}
	if err := client.ApplyPartial(ctx, dir, "app.txt", true, patch.Selection{
		Token: stagedPrev.Token,
		Hunk:  0,
		Lines: []int{1, 2},
	}); err != nil {
		t.Fatalf("ApplyPartial unstage: %v", err)
	}
	stagedAfter, _, _ := client.ReadFileAt(ctx, dir, "", "app.txt", 1024)
	if string(stagedAfter) != "one\ntwo\nthree\n" {
		t.Fatalf("expected unstaged back to original, got %q", stagedAfter)
	}
}

func TestCommitAmendFixupAndResetHard(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("v1\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	c1, err := client.Commit(ctx, dir, "first")
	if err != nil {
		t.Fatalf("Commit 1: %v", err)
	}

	// CommitAt mismatch detection
	target, err := client.CommitTargetSnapshot(ctx, dir)
	if err != nil {
		t.Fatalf("CommitTargetSnapshot: %v", err)
	}
	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("v2\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, err = client.CommitAt(ctx, dir, "stale", target)
	assertErrCode(t, err, errcodes.GitCommitTargetChanged)

	// CommitAt fresh
	target2, _ := client.CommitTargetSnapshot(ctx, dir)
	c2, err := client.CommitAt(ctx, dir, "second", target2)
	if err != nil {
		t.Fatalf("CommitAt fresh: %v", err)
	}

	// AmendCommit
	amended, err := client.AmendCommit(ctx, dir, "second amended")
	if err != nil || amended == c2 {
		t.Fatalf("AmendCommit: amended=%q err=%v", amended, err)
	}

	// Amend rejects when MERGE_HEAD exists
	gitDir, _ := client.GitDir(ctx, dir)
	_ = os.WriteFile(filepath.Join(gitDir, "MERGE_HEAD"), []byte(c1+"\n"), 0o644)
	_, err = client.AmendCommit(ctx, dir, "blocked")
	assertErrCode(t, err, errcodes.GitAmendMergeInProgress)
	_ = os.Remove(filepath.Join(gitDir, "MERGE_HEAD"))

	// CreateFixupCommit
	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("v3\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	fixSHA, err := client.CreateFixupCommit(ctx, dir, c1)
	if err != nil {
		t.Fatalf("CreateFixupCommit: %v", err)
	}
	subj := runRawGit(t, dir, "log", "-1", "--format=%s", fixSHA)
	if subj != gitcli.FixupCommitMessage("first") {
		t.Fatalf("fixup subject = %q", subj)
	}

	// ResetHeadHard back to c1
	if err := client.ResetHeadHard(ctx, dir, c1); err != nil {
		t.Fatalf("ResetHeadHard: %v", err)
	}
	content, _ := os.ReadFile(filepath.Join(dir, "f.txt"))
	if string(content) != "v1\n" {
		t.Fatalf("after reset content = %q, want v1", content)
	}

	// Reset soft preserves index + worktree
	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("v4\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, err = client.Commit(ctx, dir, "fourth")
	if err != nil {
		t.Fatalf("Commit 4: %v", err)
	}
	if err := client.Reset(ctx, dir, c1, "soft"); err != nil {
		t.Fatalf("Reset soft: %v", err)
	}
	contentAfterSoft, _ := os.ReadFile(filepath.Join(dir, "f.txt"))
	if string(contentAfterSoft) != "v4\n" {
		t.Fatalf("after soft reset content = %q, want v4", contentAfterSoft)
	}
	if err := client.Reset(ctx, dir, c1, "mixed"); err != nil {
		t.Fatalf("Reset mixed: %v", err)
	}
}

func TestDiffPreviewLiteralTruncationAndUntracked(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dir, "[a].txt"), []byte("init\n"), 0o644)
	_ = os.WriteFile(filepath.Join(dir, "a.txt"), []byte("init\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, _ = client.Commit(ctx, dir, "init")

	// Isolate [a].txt staged vs unstaged
	_ = os.WriteFile(filepath.Join(dir, "[a].txt"), []byte("staged\n"), 0o644)
	_ = client.StagePaths(ctx, dir, []string{"[a].txt"})
	_ = os.WriteFile(filepath.Join(dir, "[a].txt"), []byte("working\n"), 0o644)
	_ = os.WriteFile(filepath.Join(dir, "a.txt"), []byte("unrelated\n"), 0o644)

	p := "[a].txt"
	stagedTrue := true
	stagedFalse := false

	sPrev, err := client.Preview(ctx, dir, gitcli.PreviewOptions{Path: &p, Staged: &stagedTrue})
	if err != nil || len(sPrev.Diff.Files) != 1 || sPrev.Diff.Files[0].Path != "[a].txt" {
		t.Fatalf("staged preview: %+v err=%v", sPrev, err)
	}
	uPrev, err := client.Preview(ctx, dir, gitcli.PreviewOptions{Path: &p, Staged: &stagedFalse})
	if err != nil || len(uPrev.Diff.Files) != 1 || uPrev.Diff.Files[0].Path != "[a].txt" {
		t.Fatalf("unstaged preview: %+v err=%v", uPrev, err)
	}

	// Large file truncation (6000 lines) & expansion
	largePath := "large.txt"
	_ = os.WriteFile(filepath.Join(dir, largePath), []byte(strings.Repeat("x\n", 6000)), 0o644)
	smallView, err := client.Preview(ctx, dir, gitcli.PreviewOptions{Path: &largePath, Staged: &stagedFalse, Expanded: false})
	if err != nil || !smallView.Truncated {
		t.Fatalf("expected truncated preview, got %+v err=%v", smallView, err)
	}
	var lineSum int
	for _, h := range smallView.Diff.Files[0].Hunks {
		lineSum += len(h.Lines)
	}
	if lineSum != 5000 {
		t.Fatalf("truncated lineSum = %d, want 5000", lineSum)
	}
	expandedView, err := client.Preview(ctx, dir, gitcli.PreviewOptions{Path: &largePath, Staged: &stagedFalse, Expanded: true})
	if err != nil || expandedView.Truncated {
		t.Fatalf("expected non-truncated expanded preview, got %+v err=%v", expandedView, err)
	}

	// Path escape rejection
	bad := "../escape"
	_, err = client.Preview(ctx, dir, gitcli.PreviewOptions{Path: &bad})
	assertErrCode(t, err, errcodes.GitPathEscapesWorktree)
}

func TestDiscardPartialAndPushedOIDsInTodos(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	var baseLines []string
	for i := 1; i <= 20; i++ {
		baseLines = append(baseLines, strings.ReplaceAll("line_XX", "XX", strings.Repeat("0", 1)+string(rune('a'+i-1))))
	}
	origContent := strings.Join(baseLines, "\n") + "\n"
	_ = os.WriteFile(filepath.Join(dir, "multi.txt"), []byte(origContent), 0o644)
	_ = client.StageAll(ctx, dir)
	baseSHA, err := client.Commit(ctx, dir, "base")
	if err != nil {
		t.Fatalf("base commit: %v", err)
	}

	// Modify hunk 0 (line 2) and hunk 1 (line 19) separately
	modLines := append([]string(nil), baseLines...)
	modLines[1] = "line_0b_edited"
	modLines[18] = "line_0s_edited"
	_ = os.WriteFile(filepath.Join(dir, "multi.txt"), []byte(strings.Join(modLines, "\n")+"\n"), 0o644)

	prev, err := client.PreviewPartial(ctx, dir, "multi.txt", false)
	if err != nil {
		t.Fatalf("PreviewPartial: %v", err)
	}
	if len(prev.Hunks) != 2 {
		t.Fatalf("expected 2 hunks, got %d", len(prev.Hunks))
	}

	if err := client.DiscardPartial(ctx, dir, "multi.txt", patch.Selection{
		Token: prev.Token,
		Hunk:  0,
	}); err != nil {
		t.Fatalf("DiscardPartial hunk 0: %v", err)
	}

	afterBytes, err := os.ReadFile(filepath.Join(dir, "multi.txt"))
	if err != nil {
		t.Fatal(err)
	}
	after := string(afterBytes)
	if strings.Contains(after, "line_0b_edited") {
		t.Fatalf("expected hunk 0 edit discarded, still got:\n%s", after)
	}
	if !strings.Contains(after, "line_0s_edited") {
		t.Fatalf("expected hunk 1 edit preserved, got:\n%s", after)
	}

	// Clean working tree before testing PushedOIDsInTodos
	_ = client.DiscardWorktreeChanges(ctx, dir, []string{"multi.txt"})

	bare := filepath.Join(t.TempDir(), "origin.git")
	if cmd := exec.Command("git", "init", "--bare", bare); cmd.Run() != nil {
		t.Fatal("git init --bare failed")
	}
	if err := client.AddRemote(ctx, dir, "origin", bare); err != nil {
		t.Fatalf("AddRemote: %v", err)
	}

	_ = os.WriteFile(filepath.Join(dir, "multi.txt"), []byte("commit-1\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	c1, err := client.Commit(ctx, dir, "pushed commit")
	if err != nil {
		t.Fatal(err)
	}

	branchRes, err := exec.Command("git", "-C", dir, "rev-parse", "--abbrev-ref", "HEAD").Output()
	if err != nil {
		t.Fatal(err)
	}
	branchName := strings.TrimSpace(string(branchRes))
	if out, pushErr := exec.Command("git", "-C", dir, "push", "-u", "origin", branchName).CombinedOutput(); pushErr != nil {
		t.Fatalf("push to bare origin failed: %v (%s)", pushErr, string(out))
	}

	_ = os.WriteFile(filepath.Join(dir, "multi.txt"), []byte("commit-2\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	c2, err := client.Commit(ctx, dir, "unpushed commit")
	if err != nil {
		t.Fatal(err)
	}

	todos, err := client.PlanInteractiveRebase(ctx, dir, baseSHA)
	if err != nil {
		t.Fatalf("PlanInteractiveRebase: %v", err)
	}
	pushed, err := client.PushedOIDsInTodos(ctx, dir, baseSHA, todos)
	if err != nil {
		t.Fatalf("PushedOIDsInTodos: %v", err)
	}
	if len(pushed) != 1 || pushed[0] != c1 {
		t.Fatalf("PushedOIDsInTodos = %v, want [%s] (unpushed=%s)", pushed, c1, c2)
	}
}

func TestLockKeyTracksReplacementWorktree(t *testing.T) {
	client := newRealGitClient(t, "git")
	ctx := context.Background()
	dir := t.TempDir()
	first := filepath.Join(dir, "first")
	second := filepath.Join(dir, "second")
	for _, path := range []string{first, second} {
		if err := os.Mkdir(path, 0755); err != nil {
			t.Fatal(err)
		}
		runRawGit(t, path, "init")
		runRawGit(t, path, "-c", "user.name=Tester", "-c", "user.email=test@example.com", "commit", "--allow-empty", "-m", "base")
	}
	old, err := client.CommonGitDir(ctx, first)
	if err != nil {
		t.Fatal(err)
	}
	if err = os.Rename(first, first+"-moved"); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, second, "worktree", "add", "--detach", first, "HEAD")
	got, err := client.CommonGitDir(ctx, first)
	if err != nil {
		t.Fatal(err)
	}
	want, err := client.CommonGitDir(ctx, second)
	if err != nil || got != want || got == old {
		t.Fatalf("common dir after replacement = %s, old %s want %s: %v", got, old, want, err)
	}
}

func TestAmendRejectsChangedBranchAndHead(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()
	runRawGit(t, dir, "commit", "--allow-empty", "-m", "original")
	target := gitcli.AmendTarget{Branch: "main", SHA: strings.TrimSpace(runRawGit(t, dir, "rev-parse", "HEAD"))}
	runRawGit(t, dir, "switch", "-c", "same-tip")
	before := runRawGit(t, dir, "show-ref", "--heads")
	_, err := client.AmendCommitAt(ctx, dir, "wrong branch", target)
	assertErrCode(t, err, errcodes.GitCommitTargetChanged)
	if got := runRawGit(t, dir, "show-ref", "--heads"); got != before {
		t.Fatalf("branch switch changed refs: %s", got)
	}
	runRawGit(t, dir, "switch", "main")
	if err := os.WriteFile(filepath.Join(dir, "later.txt"), []byte("later"), 0644); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, dir, "add", "later.txt")
	runRawGit(t, dir, "commit", "-m", "later")
	before = runRawGit(t, dir, "show-ref", "--heads")
	_, err = client.AmendCommitAt(ctx, dir, "wrong commit", target)
	assertErrCode(t, err, errcodes.GitCommitTargetChanged)
	if got := runRawGit(t, dir, "show-ref", "--heads"); got != before {
		t.Fatalf("HEAD advance changed refs: %s", got)
	}
	target.SHA = strings.TrimSpace(runRawGit(t, dir, "rev-parse", "HEAD"))
	if _, err := client.AmendCommitAt(ctx, dir, "reviewed", target); err != nil {
		t.Fatal(err)
	}
}

func TestDiscardUsesDisplayedSnapshot(t *testing.T) {
	dir, c := initTestRepo(t)
	ctx := context.Background()
	rel := "two.txt"
	staged := false
	filename := filepath.Join(dir, rel)
	lines := strings.Split(strings.Repeat("original\n", 32), "\n")
	write := func() {
		t.Helper()
		if err := os.WriteFile(filename, []byte(strings.Join(lines, "\n")), 0644); err != nil {
			t.Fatal(err)
		}
	}
	write()
	runRawGit(t, dir, "add", ".")
	runRawGit(t, dir, "commit", "-m", "base")
	lines[25] = "reviewed change"
	write()
	viewed, err := c.Preview(ctx, dir, gitcli.PreviewOptions{Path: &rel, Staged: &staged})
	if err != nil || viewed.DiscardToken == "" {
		t.Fatalf("preview: %v", err)
	}
	selection := patch.Selection{Token: viewed.DiscardToken, Hunk: 0}
	lines[2] = "unreviewed change"
	write()
	assertErrCode(t, c.DiscardPartial(ctx, dir, rel, selection), errcodes.GitPartialUnavailable)
	if b, err := os.ReadFile(filename); err != nil || string(b) != strings.Join(lines, "\n") {
		t.Fatal("stale discard modified worktree", err)
	}
	lines[2] = "original"
	write()
	if err := c.DiscardPartial(ctx, dir, rel, selection); err != nil {
		t.Fatal(err)
	}
	if out := runRawGit(t, dir, "diff"); out != "" {
		t.Fatal(out)
	}
}
