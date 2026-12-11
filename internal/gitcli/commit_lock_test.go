package gitcli

import (
	"context"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

func TestCommitAtRechecksTargetUnderWriteLock(t *testing.T) {
	dir := t.TempDir()
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %s: %v", args, out, err)
		}
		return strings.TrimSpace(string(out))
	}
	git("init", "-b", "main")
	git("config", "user.name", "Test User")
	git("config", "user.email", "test@example.com")
	git("config", "core.autocrlf", "false")
	git("config", "commit.gpgsign", "false")
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("base\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	git("commit", "-m", "base")

	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	ctx := context.Background()

	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("reviewed\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := client.StageAll(ctx, dir); err != nil {
		t.Fatal(err)
	}
	expected, err := client.CommitTargetSnapshot(ctx, dir)
	if err != nil {
		t.Fatal(err)
	}

	key := client.lockKey(ctx, dir)
	release := holdWrite(t, client.locker, key)
	waiting := armBeforeRepoLock(t, client.locker)
	errCh := startLock(t, func() error {
		_, commitErr := client.CommitAt(ctx, dir, "stale window", expected)
		return commitErr
	})
	waitBeforeRepoLock(t, errCh, waiting)
	// Mutate the index out from under the reviewed snapshot while CommitAt
	// still waits for the write lock, then let the checked write proceed.
	if err := os.WriteFile(filepath.Join(dir, "f.txt"), []byte("raced\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	git("add", "f.txt")
	release()

	commitErr := awaitLock(t, errCh, "CommitAt")
	var appErr *domain.AppError
	if !errors.As(commitErr, &appErr) || appErr.Code != errcodes.GitCommitTargetChanged {
		t.Fatalf("CommitAt = %v, want %s", commitErr, errcodes.GitCommitTargetChanged)
	}
	if got := git("log", "-1", "--format=%s"); got == "stale window" {
		t.Fatal("CommitAt committed after the reviewed index changed")
	}
}
