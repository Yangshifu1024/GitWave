package gitcli_test

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/askpass"
)

func TestMain(m *testing.M) {
	if handled, code := askpass.DispatchInternalMode(os.Args[1:]); handled {
		os.Exit(code)
	}
	// Host profiles may enable commit signing; keep package tests hermetic.
	_ = os.Setenv("GIT_CONFIG_GLOBAL", os.DevNull)
	_ = os.Setenv("GIT_CONFIG_SYSTEM", os.DevNull)
	os.Exit(m.Run())
}

func TestBranchesHistoryBlameAndTags(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dir, "main.go"), []byte("package main\nfunc main() {}\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	c1, err := client.Commit(ctx, dir, "feat: first commit\n\ndetailed body")
	if err != nil {
		t.Fatalf("commit 1: %v", err)
	}

	if err := client.CreateBranch(ctx, dir, "feature/x", c1, false); err != nil {
		t.Fatalf("CreateBranch: %v", err)
	}
	if err := client.CheckoutBranch(ctx, dir, "feature/x", false); err != nil {
		t.Fatalf("CheckoutBranch: %v", err)
	}
	_ = os.WriteFile(filepath.Join(dir, "main.go"), []byte("package main\nfunc main() { println(1) }\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	c2, err := client.Commit(ctx, dir, "feat: second commit")
	if err != nil {
		t.Fatalf("commit 2: %v", err)
	}

	// Branches & delete checked-out branch refusal
	branches, err := client.ListBranches(ctx, dir)
	if err != nil || len(branches) != 2 {
		t.Fatalf("ListBranches: %+v err=%v", branches, err)
	}
	err = client.DeleteBranch(ctx, dir, "feature/x", false)
	assertErrCode(t, err, errcodes.GitBranchDeleteCheckedOut)

	if err := client.RenameBranch(ctx, dir, "feature/x", "feature/renamed", false); err != nil {
		t.Fatalf("RenameBranch: %v", err)
	}

	// History log, pagination, cursor expiration, details, route
	page1, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1})
	if err != nil || len(page1.Commits) != 1 || !page1.HasMore || page1.NextCursor == nil {
		t.Fatalf("page1: %+v err=%v", page1, err)
	}
	page2, err := client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *page1.NextCursor})
	if err != nil || len(page2.Commits) != 1 || page2.HasMore {
		t.Fatalf("page2: %+v err=%v", page2, err)
	}
	// Mutate ref -> cursor expires
	_ = client.CreateBranch(ctx, dir, "temp-cursor", c2, false)
	_, err = client.CommitLogPage(ctx, dir, gitcli.HistoryPageOptions{Limit: 1, Cursor: *page1.NextCursor})
	assertErrCode(t, err, errcodes.GitHistoryCursorExpired)

	details, err := client.CommitDetails(ctx, dir, c1)
	if err != nil || details.SHA != c1 || len(details.Files) != 1 || details.Files[0].Path != "main.go" {
		t.Fatalf("CommitDetails: %+v err=%v", details, err)
	}

	// Blame
	blame, err := client.BlameFile(ctx, dir, "main.go")
	if err != nil || len(blame) != 2 || blame[1].SHA != c2 {
		t.Fatalf("BlameFile: %+v err=%v", blame, err)
	}

	// Tags
	if err := client.CreateTag(ctx, dir, "v1.0.0", c2, "release v1.0.0", true); err != nil {
		t.Fatalf("CreateTag: %v", err)
	}
	tags, err := client.ListTags(ctx, dir)
	if err != nil || len(tags) != 1 || !tags[0].IsAnnotated || tags[0].TargetSHA != c2 {
		t.Fatalf("ListTags: %+v err=%v", tags, err)
	}
	if err := client.DeleteTag(ctx, dir, "v1.0.0"); err != nil {
		t.Fatalf("DeleteTag: %v", err)
	}
}

func TestMergeConflictsStashAndRevert(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dir, "shared.txt"), []byte("base\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	baseSHA, _ := client.Commit(ctx, dir, "base")

	_ = client.CreateBranch(ctx, dir, "topic", baseSHA, false)
	_ = client.CheckoutBranch(ctx, dir, "topic", false)
	_ = os.WriteFile(filepath.Join(dir, "shared.txt"), []byte("theirs\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, _ = client.Commit(ctx, dir, "topic edit")

	_ = client.CheckoutBranch(ctx, dir, "main", false)
	_ = os.WriteFile(filepath.Join(dir, "shared.txt"), []byte("ours\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, _ = client.Commit(ctx, dir, "main edit")

	// MergePreview predicts conflict without mutating worktree
	preview, err := client.MergePreview(ctx, dir, "topic")
	if err != nil || preview.Kind != gitcli.MergeKindConflicts || len(preview.Conflicts) != 1 {
		t.Fatalf("MergePreview: %+v err=%v", preview, err)
	}
	if err := client.EnsureClean(ctx, dir); err != nil {
		t.Fatalf("MergePreview dirtied worktree: %v", err)
	}

	// MergeBranch hits conflict, inspect 3 sides, resolve & commit
	mRes, err := client.MergeBranch(ctx, dir, "topic", false)
	if err != nil || mRes.Kind != gitcli.MergeKindConflicts {
		t.Fatalf("MergeBranch: %+v err=%v", mRes, err)
	}
	sides, err := client.GetConflictSides(ctx, dir, "shared.txt")
	if err != nil || sides.Base == nil || *sides.Base != "base\n" || *sides.Ours != "ours\n" || *sides.Theirs != "theirs\n" {
		t.Fatalf("GetConflictSides: %+v err=%v", sides, err)
	}
	if err := client.ResolveConflict(ctx, dir, "shared.txt", "ours+theirs\n"); err != nil {
		t.Fatalf("ResolveConflict: %v", err)
	}
	mergeCommitSHA, err := client.Commit(ctx, dir, "merge topic")
	if err != nil || mergeCommitSHA == "" {
		t.Fatalf("Commit merge: %v", err)
	}

	// Revert merge commit must reject with GitRevertMergeCommit
	err = client.RevertCommit(ctx, dir, mergeCommitSHA)
	assertErrCode(t, err, errcodes.GitRevertMergeCommit)

	// Stash save (with untracked), diff, pop
	_ = os.WriteFile(filepath.Join(dir, "shared.txt"), []byte("wip\n"), 0o644)
	_ = os.WriteFile(filepath.Join(dir, "untracked.txt"), []byte("u1\n"), 0o644)
	stashOID, err := client.SaveStash(ctx, dir, "wip stash", true)
	if err != nil || stashOID == "" {
		t.Fatalf("SaveStash: oid=%q err=%v", stashOID, err)
	}
	stashes, err := client.ListStashes(ctx, dir)
	if err != nil || len(stashes) != 1 {
		t.Fatalf("ListStashes: %+v err=%v", stashes, err)
	}
	sDiff, err := client.StashDiff(ctx, dir, stashOID)
	if err != nil || len(sDiff.Files) != 2 {
		t.Fatalf("StashDiff: %+v err=%v", sDiff, err)
	}
	if err := client.PopStash(ctx, dir, 0); err != nil {
		t.Fatalf("PopStash: %v", err)
	}
}

func TestNonPTYInteractiveRebaseEndToEnd(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("0\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	baseSHA, _ := client.Commit(ctx, dir, "base")

	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("1\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, _ = client.Commit(ctx, dir, "first")

	_ = os.WriteFile(filepath.Join(dir, "dropme.txt"), []byte("tmp\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, _ = client.Commit(ctx, dir, "to drop")

	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("2\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	_, _ = client.Commit(ctx, dir, "fixup! first")

	todos, err := client.PlanInteractiveRebase(ctx, dir, baseSHA)
	if err != nil || len(todos) != 3 {
		t.Fatalf("PlanInteractiveRebase: %+v err=%v", todos, err)
	}

	// Test squash-first rejection
	badTodos := append([]gitcli.InteractiveRebaseTodo(nil), todos...)
	badTodos[0].Action = gitcli.IRebaseFixup
	_, err = client.ExecuteInteractiveRebase(ctx, dir, baseSHA, badTodos, "")
	assertErrCode(t, err, errcodes.GitSquashFirstCommit)

	// Autosquash + reword + drop
	todos = gitcli.AutosquashTodos(todos)
	if todos[0].Summary != "first" || todos[1].Action != gitcli.IRebaseFixup {
		t.Fatalf("AutosquashTodos unexpected order: %+v", todos)
	}
	rewordMsg := "first reworded & squashed"
	todos[0].Action = gitcli.IRebaseReword
	todos[0].NewMessage = &rewordMsg
	todos[2].Action = gitcli.IRebaseDrop

	paused, err := client.ExecuteInteractiveRebase(ctx, dir, baseSHA, todos, "")
	if err != nil || paused {
		t.Fatalf("ExecuteInteractiveRebase: paused=%v err=%v", paused, err)
	}

	commits, err := client.CommitLog(ctx, dir, 10, "")
	if err != nil || len(commits) != 2 {
		t.Fatalf("expected 2 commits after drop+fixup, got %+v err=%v", commits, err)
	}
	if commits[0].MessageSummary != "first reworded & squashed" {
		t.Fatalf("reworded summary = %q", commits[0].MessageSummary)
	}
	if _, statErr := os.Stat(filepath.Join(dir, "dropme.txt")); !os.IsNotExist(statErr) {
		t.Fatal("expected dropme.txt removed by dropped commit")
	}
}

func TestRemotesSyncForceWithLeaseAndStagedClone(t *testing.T) {
	bareDir := filepath.Join(t.TempDir(), "remote.git")
	runRawGit(t, filepath.Dir(bareDir), "init", "--bare", "-b", "main", bareDir)

	dirA, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dirA, "README.md"), []byte("hello\n"), 0o644)
	_ = client.StageAll(ctx, dirA)
	_, _ = client.Commit(ctx, dirA, "init")

	if err := client.AddRemote(ctx, dirA, "origin", bareDir); err != nil {
		t.Fatalf("AddRemote: %v", err)
	}
	pushRes, err := client.Push(ctx, dirA, gitcli.PushOptions{Remote: "origin", Branch: "main", SetUpstream: true})
	if err != nil || !pushRes.Pushed {
		t.Fatalf("Push initial: %+v err=%v", pushRes, err)
	}

	// Staged clone into dirB
	dirB := filepath.Join(t.TempDir(), "cloned")
	if err := client.CloneRepoStaged(ctx, bareDir, dirB, gitcli.CloneOptions{}); err != nil {
		t.Fatalf("CloneRepoStaged: %v", err)
	}
	// Non-empty dest fails
	err = client.CloneRepoStaged(ctx, bareDir, dirB, gitcli.CloneOptions{})
	assertErrCode(t, err, errcodes.UsecaseCloneDestNotEmpty)

	// Configure identity in dirB, push a new commit from dirB
	runRawGit(t, dirB, "config", "user.name", "Bob")
	runRawGit(t, dirB, "config", "user.email", "bob@example.com")
	_ = os.WriteFile(filepath.Join(dirB, "bob.txt"), []byte("bob\n"), 0o644)
	_ = client.StageAll(ctx, dirB)
	bobSHA, _ := client.Commit(ctx, dirB, "bob commit")
	_, err = client.Push(ctx, dirB, gitcli.PushOptions{Remote: "origin", Branch: "main"})
	if err != nil {
		t.Fatalf("Push from dirB: %v", err)
	}

	// dirA tries --force-with-lease with stale expected OID -> GitPushLeaseStale
	staleOID := strings.Repeat("0", 40)
	_ = os.WriteFile(filepath.Join(dirA, "alice.txt"), []byte("alice\n"), 0o644)
	_ = client.StageAll(ctx, dirA)
	_, _ = client.Commit(ctx, dirA, "alice commit")

	_, err = client.Push(ctx, dirA, gitcli.PushOptions{
		Remote:            "origin",
		Branch:            "main",
		ForceWithLease:    true,
		ExpectedRemoteOID: staleOID,
	})
	assertErrCode(t, err, errcodes.GitPushLeaseStale)

	// ForceWithLease with actual bobSHA succeeds
	_, err = client.Push(ctx, dirA, gitcli.PushOptions{
		Remote:            "origin",
		Branch:            "main",
		ForceWithLease:    true,
		ExpectedRemoteOID: bobSHA,
	})
	if err != nil {
		t.Fatalf("Push force-with-lease with fresh OID failed: %v", err)
	}

	// Fetch & remote details
	if err := client.Fetch(ctx, dirB, gitcli.FetchOptions{Remote: "origin", Prune: true}); err != nil {
		t.Fatalf("Fetch: %v", err)
	}
	details, err := client.ListRemoteDetails(ctx, dirA)
	if err != nil || len(details) != 1 || details[0].URL != bareDir {
		t.Fatalf("ListRemoteDetails: %+v err=%v", details, err)
	}
}

func TestWorktreesHooksLfsAndHealth(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dir, "big.dat"), []byte(strings.Repeat("A", 4096)), 0o644)
	_ = client.StageAll(ctx, dir)
	_, _ = client.Commit(ctx, dir, "add big.dat")

	// Worktrees
	wtPath := filepath.Join(t.TempDir(), "wt-feat")
	if err := client.AddWorktree(ctx, dir, wtPath, "wt-branch", true); err != nil {
		t.Fatalf("AddWorktree: %v", err)
	}
	wts, err := client.ListWorktrees(ctx, dir)
	if err != nil || len(wts) != 2 || !wts[0].IsMain {
		t.Fatalf("ListWorktrees: %+v err=%v", wts, err)
	}
	err = client.RemoveWorktree(ctx, dir, wts[0].Path, false)
	assertErrCode(t, err, errcodes.GitWorktreeRemoveMain)
	if err := client.RemoveWorktree(ctx, dir, wtPath, false); err != nil {
		t.Fatalf("RemoveWorktree: %v", err)
	}

	// Hooks
	if err := client.WriteHook(ctx, dir, "pre-commit", "#!/bin/sh\nexit 0\n"); err != nil {
		t.Fatalf("WriteHook: %v", err)
	}
	script, err := client.ReadHook(ctx, dir, "pre-commit")
	if err != nil || !strings.Contains(script, "exit 0") {
		t.Fatalf("ReadHook: %q err=%v", script, err)
	}
	hooks, err := client.ListHooks(ctx, dir)
	if err != nil {
		t.Fatalf("ListHooks: %v", err)
	}
	foundExec := false
	for _, h := range hooks {
		if h.Name == "pre-commit" && h.Exists && (runtime.GOOS == "windows" || h.Executable) {
			foundExec = true
		}
	}
	if !foundExec {
		t.Fatalf("expected executable pre-commit hook in %+v", hooks)
	}
	assertErrCode(t, client.WriteHook(ctx, dir, "bad-hook", "x"), errcodes.GitHookInvalidName)

	// LFS pattern validation
	_, err = gitcli.ValidateLfsPattern("bad pattern")
	assertErrCode(t, err, errcodes.GitLfsPatternSpaces)
	_, err = gitcli.ValidateLfsPattern("#comment")
	assertErrCode(t, err, errcodes.GitLfsPatternComment)

	// Health
	health, err := client.CollectHealth(ctx, dir, 30)
	if err != nil || len(health.LargeFiles) == 0 || health.LargeFiles[0].Path != "big.dat" {
		t.Fatalf("CollectHealth: %+v err=%v", health, err)
	}
}

var _ = domain.StashActionApply

func TestKeepConflictDeletionRequiresMissingUnmergedPath(t *testing.T) {
	dir, c := initTestRepo(t)
	ctx := context.Background()
	rel := "conflicted.txt"
	path := filepath.Join(dir, rel)
	commit := func(message string) {
		t.Helper()
		if err := os.WriteFile(path, []byte(message), 0644); err != nil {
			t.Fatal(err)
		}
		runRawGit(t, dir, "add", "--", rel)
		runRawGit(t, dir, "commit", "-m", message)
	}
	commit("base")
	runRawGit(t, dir, "switch", "-c", "side")
	commit("side")
	runRawGit(t, dir, "switch", "main")
	commit("main")
	if res, err := c.MergeBranch(ctx, dir, "side", false); err != nil || res.Kind != gitcli.MergeKindConflicts {
		t.Fatal(res, err)
	}
	if err := c.KeepConflictDeletion(ctx, dir, rel); err == nil {
		t.Fatal("accepted a present path")
	}
	if err := os.Remove(path); err != nil {
		t.Fatal(err)
	}
	if err := c.KeepConflictDeletion(ctx, dir, rel); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(path); !os.IsNotExist(err) {
		t.Fatal("recreated worktree file", err)
	}
	if got := runRawGit(t, dir, "ls-files", "--", rel); got != "" {
		t.Fatalf("index still contains %q", got)
	}
	if err := c.KeepConflictDeletion(ctx, dir, rel); err == nil {
		t.Fatal("accepted a resolved path")
	}
}

func TestDeleteUnmergedBranchRequiresForce(t *testing.T) {
	dir, client := initTestRepo(t)
	ctx := context.Background()

	_ = os.WriteFile(filepath.Join(dir, "base.txt"), []byte("base\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	baseSHA, err := client.Commit(ctx, dir, "base commit")
	if err != nil {
		t.Fatalf("base commit: %v", err)
	}

	if err := client.CreateBranch(ctx, dir, "feature/unmerged", baseSHA, false); err != nil {
		t.Fatalf("CreateBranch: %v", err)
	}
	if err := client.CheckoutBranch(ctx, dir, "feature/unmerged", false); err != nil {
		t.Fatalf("CheckoutBranch feature: %v", err)
	}
	_ = os.WriteFile(filepath.Join(dir, "feat.txt"), []byte("feat\n"), 0o644)
	_ = client.StageAll(ctx, dir)
	if _, err := client.Commit(ctx, dir, "unmerged commit"); err != nil {
		t.Fatalf("feature commit: %v", err)
	}
	if err := client.CheckoutBranch(ctx, dir, "main", false); err != nil {
		t.Fatalf("CheckoutBranch main: %v", err)
	}

	err = client.DeleteBranch(ctx, dir, "feature/unmerged", false)
	assertErrCode(t, err, errcodes.GitBranchDeleteNotMerged)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) {
		t.Fatalf("expected *domain.AppError, got %T", err)
	}
	foundName := ""
	for _, p := range appErr.Params {
		if p.Key == "name" {
			foundName = p.Value
		}
	}
	if foundName != "feature/unmerged" {
		t.Fatalf("expected name param feature/unmerged, got %q (%+v)", foundName, appErr.Params)
	}

	if err := client.DeleteBranch(ctx, dir, "feature/unmerged", true); err != nil {
		t.Fatalf("force DeleteBranch: %v", err)
	}
	branches, err := client.ListBranches(ctx, dir)
	if err != nil {
		t.Fatalf("ListBranches: %v", err)
	}
	for _, b := range branches {
		if b.Name == "feature/unmerged" {
			t.Fatal("expected feature/unmerged to be deleted after force delete")
		}
	}
}
