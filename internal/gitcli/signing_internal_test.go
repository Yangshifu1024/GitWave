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
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestRollbackSigningFailureAbortsWithCanceledContext(t *testing.T) {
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
	write := func(name, content string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("a.txt", "base\n")
	git("add", "a.txt")
	git("commit", "-m", "base")
	write("a.txt", "main\n")
	git("add", "a.txt")
	git("commit", "-m", "main")
	mainTip := git("rev-parse", "HEAD")
	git("checkout", "-b", "topic", "HEAD^")
	write("a.txt", "topic\n")
	git("add", "a.txt")
	git("commit", "-m", "topic")
	git("checkout", "main")

	cmd := exec.Command("git", "rebase", "topic")
	cmd.Dir = dir
	_ = cmd.Run() // conflict leaves rebase-merge in place
	client, err := NewClient(ClientOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = client.Close() })
	live := context.Background()
	if !client.IsRebaseInProgress(live, dir) {
		t.Fatal("expected conflicted rebase to leave rebase-merge active")
	}

	canceled, cancel := context.WithCancel(context.Background())
	cancel()
	res := oscommands.Result{
		ExitCode: 128,
		Stderr:   []byte("error: gpg failed to sign the data\nfatal: failed to write commit object"),
	}
	err = client.rollbackSigningFailure(canceled, dir, "rebase", res)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr.Code != errcodes.GitSigningFailed {
		t.Fatalf("rollback = %v, want %s", err, errcodes.GitSigningFailed)
	}
	if client.IsRebaseInProgress(live, dir) {
		t.Fatal("canceled operation context prevented signing-failure abort")
	}
	if got := git("rev-parse", "HEAD"); got != mainTip {
		t.Fatalf("HEAD after abort = %s, want main tip %s", got, mainTip)
	}
	if status := git("status", "--porcelain"); status != "" {
		t.Fatalf("repository left dirty after canceled-context abort: %q", status)
	}
}
