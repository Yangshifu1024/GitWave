package gitcli_test

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/watcher"
)

// Headless smoke covering the post-#422 follow-up scenarios: amend target
// binding, conflict keep-deletion, nested directory rename refresh, and
// signing-failure abort.
func TestPostMergeFollowupSmoke(t *testing.T) {
	ctx := context.Background()

	t.Run("amend keeps reviewed target binding", func(t *testing.T) {
		dir, client := initTestRepo(t)
		if err := os.WriteFile(filepath.Join(dir, "smoke.txt"), []byte("one\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		if err := client.StageAll(ctx, dir); err != nil {
			t.Fatal(err)
		}
		sha, err := client.Commit(ctx, dir, "smoke base")
		if err != nil {
			t.Fatal(err)
		}
		stale := gitcli.AmendTarget{Branch: "main", SHA: sha}
		if err := os.WriteFile(filepath.Join(dir, "smoke.txt"), []byte("two\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		if err := client.StageAll(ctx, dir); err != nil {
			t.Fatal(err)
		}
		amended, err := client.AmendCommitAt(ctx, dir, "smoke amended", stale)
		if err != nil {
			t.Fatal(err)
		}
		if amended == sha {
			t.Fatal("expected amend to rewrite HEAD")
		}
		_, err = client.AmendCommitAt(ctx, dir, "stale", stale)
		assertErrCode(t, err, errcodes.GitCommitTargetChanged)
	})

	t.Run("conflict keep-deletion resolves under review binding", func(t *testing.T) {
		dir, client := initTestRepo(t)
		if err := os.WriteFile(filepath.Join(dir, "gone.txt"), []byte("base\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		runRawGit(t, dir, "add", "gone.txt")
		runRawGit(t, dir, "commit", "-m", "add gone")
		runRawGit(t, dir, "checkout", "-b", "other")
		if err := os.WriteFile(filepath.Join(dir, "gone.txt"), []byte("other\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		runRawGit(t, dir, "add", "gone.txt")
		runRawGit(t, dir, "commit", "-m", "modify gone")
		runRawGit(t, dir, "checkout", "main")
		runRawGit(t, dir, "rm", "gone.txt")
		runRawGit(t, dir, "commit", "-m", "delete gone")
		cmd := exec.Command("git", "merge", "--no-commit", "--no-ff", "other")
		cmd.Dir = dir
		_ = cmd.Run()
		if !client.IsMergeInProgress(ctx, dir) {
			t.Fatal("expected delete/modify merge to stay in progress")
		}
		conflicts, err := client.ListConflicts(ctx, dir)
		if err != nil {
			t.Fatal(err)
		}
		found := false
		for _, c := range conflicts {
			if c.Path == "gone.txt" && c.IsDeleteModify {
				found = true
				break
			}
		}
		if !found {
			t.Fatalf("expected delete/modify conflict for gone.txt, got %+v", conflicts)
		}
		// Keep-deletion requires the worktree path to stay absent.
		_ = os.Remove(filepath.Join(dir, "gone.txt"))
		if err := client.KeepConflictDeletion(ctx, dir, "gone.txt"); err != nil {
			t.Fatal(err)
		}
		still, err := client.ListConflicts(ctx, dir)
		if err != nil {
			t.Fatal(err)
		}
		for _, c := range still {
			if c.Path == "gone.txt" {
				t.Fatal("gone.txt conflict remained after keep-deletion")
			}
		}
		if err := client.AbortMerge(ctx, dir); err != nil {
			t.Fatal(err)
		}
	})

	t.Run("nested directory rename still notifies", func(t *testing.T) {
		root := t.TempDir()
		deep := filepath.Join(root, "src", "feature", "detail")
		if err := os.MkdirAll(deep, 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.MkdirAll(filepath.Join(root, ".git", "refs", "heads"), 0o755); err != nil {
			t.Fatal(err)
		}
		w := watcher.NewRepoWatcher(20 * time.Millisecond)
		t.Cleanup(func() { _ = w.Close() })
		changes := make(chan struct{}, 4)
		if err := w.Watch(root, func() {
			select {
			case changes <- struct{}{}:
			default:
			}
		}); err != nil {
			t.Fatal(err)
		}
		renamed := filepath.Join(root, "renamed")
		if err := os.Rename(filepath.Join(root, "src"), renamed); err != nil {
			t.Fatal(err)
		}
		select {
		case <-changes:
		case <-time.After(3 * time.Second):
			t.Fatal("no watcher notification after nested directory rename")
		}
		if err := os.WriteFile(filepath.Join(renamed, "feature", "detail", "after.txt"), []byte("x"), 0o644); err != nil {
			t.Fatal(err)
		}
		select {
		case <-changes:
		case <-time.After(3 * time.Second):
			t.Fatal("no watcher notification after edit in renamed tree")
		}
	})

	t.Run("signing failure aborts rebase", func(t *testing.T) {
		dir, client := initTestRepo(t)
		if err := os.WriteFile(filepath.Join(dir, "base.txt"), []byte("base\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		runRawGit(t, dir, "add", "base.txt")
		runRawGit(t, dir, "commit", "-m", "base")
		baseSHA := runRawGit(t, dir, "rev-parse", "HEAD")
		if err := os.WriteFile(filepath.Join(dir, "main-only.txt"), []byte("main\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		runRawGit(t, dir, "add", "main-only.txt")
		runRawGit(t, dir, "commit", "-m", "main only")
		runRawGit(t, dir, "checkout", "-b", "sign-topic", baseSHA)
		if err := os.WriteFile(filepath.Join(dir, "topic-only.txt"), []byte("topic\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		runRawGit(t, dir, "add", "topic-only.txt")
		runRawGit(t, dir, "commit", "-m", "topic only")
		runRawGit(t, dir, "checkout", "main")
		runRawGit(t, dir, "config", "commit.gpgsign", "true")
		runRawGit(t, dir, "config", "gpg.format", "openpgp")
		runRawGit(t, dir, "config", "gpg.program", filepath.Join(t.TempDir(), "missing-signer"))
		_, err := client.RebaseBranch(ctx, dir, "sign-topic")
		assertErrCode(t, err, errcodes.GitSigningFailed)
		if client.IsRebaseInProgress(ctx, dir) {
			t.Fatal("signing failure left rebase active")
		}
	})
}
