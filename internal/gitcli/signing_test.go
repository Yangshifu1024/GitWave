package gitcli_test

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

func testSSHSigning(t *testing.T, dir string) string {
	t.Helper()
	prog, err := exec.LookPath("ssh-keygen")
	if err != nil {
		t.Skip("ssh-keygen unavailable")
	}
	key := filepath.Join(t.TempDir(), "id_ed25519")
	if out, err := exec.Command(prog, "-q", "-t", "ed25519", "-N", "", "-f", key).CombinedOutput(); err != nil {
		t.Fatal(err, string(out))
	}
	pub, err := os.ReadFile(key + ".pub")
	if err != nil {
		t.Fatal(err)
	}
	allowed := filepath.Join(t.TempDir(), "signers")
	if err := os.WriteFile(allowed, append([]byte("test@example.com "), pub...), 0600); err != nil {
		t.Fatal(err)
	}
	for k, v := range map[string]string{"commit.gpgsign": "true", "gpg.format": "ssh", "user.signingkey": key, "gpg.ssh.allowedSignersFile": allowed, "gpg.ssh.program": prog} {
		runRawGit(t, dir, "config", k, v)
	}
	return key
}

func testSignedCommit(t *testing.T, dir, ref string) {
	t.Helper()
	runRawGit(t, dir, "verify-commit", ref)
	if !strings.Contains(runRawGit(t, dir, "cat-file", "-p", ref), "\ngpgsig ") {
		t.Fatal("missing signature", ref)
	}
}

func writeCommit(ctx context.Context, t *testing.T, c *gitcli.GitClient, dir, path, content string) string {
	t.Helper()
	if err := os.WriteFile(filepath.Join(dir, path), []byte(content+"\n"), 0600); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, dir, "add", path)
	sha, err := c.Commit(ctx, dir, content)
	if err != nil {
		t.Fatal(err)
	}
	return sha
}

func TestSSHSigningRewriteOperationsAndVerification(t *testing.T) {
	ctx := context.Background()
	dir, c := initTestRepo(t)
	unsigned := writeCommit(t.Context(), t, c, dir, "a", "base")
	details, err := c.VerifyCommitSignature(ctx, dir, unsigned)
	if err != nil || details != nil {
		t.Fatal(err, details)
	}
	key := testSSHSigning(t, dir)
	cfg, err := c.SigningConfig(ctx, dir)
	if err != nil || !cfg.Enabled || cfg.Format != "SSH" || cfg.Key != key {
		t.Fatal(cfg, err)
	}
	sha := writeCommit(t.Context(), t, c, dir, "b", "normal")
	testSignedCommit(t, dir, sha)
	details, err = c.VerifyCommitSignature(ctx, dir, sha)
	if err != nil || details == nil || details.Status != "verified" || details.Fingerprint == "" || details.Signer != "test@example.com" {
		t.Fatal(err, details)
	}
	// Alter the commit message but preserve the signature and tree.
	original := runRawGit(t, dir, "cat-file", "commit", sha)
	forged := exec.Command("git", "hash-object", "-t", "commit", "-w", "--stdin")
	forged.Dir = dir
	forged.Stdin = strings.NewReader(original + " (changed)\n")
	forgedSHA, err := forged.Output()
	if err != nil {
		t.Fatal(err)
	}
	invalid, err := c.VerifyCommitSignature(ctx, dir, strings.TrimSpace(string(forgedSHA)))
	if err != nil || invalid == nil || invalid.Status != "invalid" {
		t.Fatal(err, invalid)
	}
	allowed := runRawGit(t, dir, "config", "--get", "gpg.ssh.allowedSignersFile")
	runRawGit(t, dir, "config", "--unset", "gpg.ssh.allowedSignersFile")
	details, err = c.VerifyCommitSignature(ctx, dir, sha)
	if err != nil || details == nil || details.Status != "unverified" {
		t.Fatal(err, details)
	}
	runRawGit(t, dir, "config", "gpg.ssh.allowedSignersFile", allowed)
	amended, err := c.AmendCommit(ctx, dir, "amended")
	if err != nil {
		t.Fatal(err)
	}
	testSignedCommit(t, dir, amended)
	runRawGit(t, dir, "checkout", "-b", "topic", unsigned)
	pick := writeCommit(t.Context(), t, c, dir, "new", "pick")
	runRawGit(t, dir, "checkout", "main")
	if err := c.CherryPickCommit(ctx, dir, pick); err != nil {
		t.Fatal(err)
	}
	testSignedCommit(t, dir, "HEAD")
	if err := c.RevertCommit(ctx, dir, "HEAD"); err != nil {
		t.Fatal(err)
	}
	testSignedCommit(t, dir, "HEAD")
	writeCommit(t.Context(), t, c, dir, "a", "main change")
	runRawGit(t, dir, "checkout", "topic")
	writeCommit(t.Context(), t, c, dir, "a", "topic change")
	if _, err := c.MergeBranch(ctx, dir, "main", true); err != nil {
		t.Fatal(err)
	}
	if err := c.ResolveConflict(ctx, dir, "a", "resolved\n"); err != nil {
		t.Fatal(err)
	}
	merged, err := c.Commit(ctx, dir, "resolve")
	if err != nil {
		t.Fatal(err)
	}
	testSignedCommit(t, dir, merged)
	runRawGit(t, dir, "checkout", "main")
	if _, err := c.MergeBranch(ctx, dir, "topic", true); err != nil {
		t.Fatal(err)
	}
	testSignedCommit(t, dir, "HEAD")
	runRawGit(t, dir, "checkout", "-b", "rewrite", unsigned)
	writeCommit(t.Context(), t, c, dir, "other", "before rebase")
	if paused, err := c.RebaseBranch(ctx, dir, "main"); err != nil || paused {
		t.Fatal(paused, err)
	}
	testSignedCommit(t, dir, "HEAD")
	// Reword, squash, fixup, and edit each generate or amend a signed commit.
	for _, entry := range []string{"squash", "fixup", "edit"} {
		writeCommit(t.Context(), t, c, dir, entry, entry)
	}
	todos, err := c.PlanInteractiveRebase(ctx, dir, "main")
	if err != nil || len(todos) != 4 {
		t.Fatal(err, todos)
	}
	message := "rewritten"
	todos[0].Action = gitcli.IRebaseReword
	todos[0].NewMessage = &message
	todos[1].Action = gitcli.IRebaseSquash
	todos[2].Action = gitcli.IRebaseFixup
	todos[3].Action = gitcli.IRebaseEdit
	if _, err := c.ExecuteInteractiveRebase(ctx, dir, "main", todos, ""); err != nil {
		t.Fatal(err)
	}
	testSignedCommit(t, dir, "HEAD^")
	if err := os.WriteFile(filepath.Join(dir, "edit"), []byte("edited while paused\n"), 0600); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, dir, "add", "edit")
	if paused, err := c.RebaseContinue(ctx, dir); err != nil || paused {
		t.Fatal(err, paused)
	}
	testSignedCommit(t, dir, "HEAD")
}

func TestOpenPGPSigning(t *testing.T) {
	prog, err := exec.LookPath("gpg")
	if err != nil {
		t.Skip("gpg unavailable")
	}
	// Use a short, private home to fit the gpg-agent Unix-domain socket path.
	keyHome, err := os.MkdirTemp("", "gw-gpg-")
	if err != nil {
		t.Fatal(err)
	}
	gpgHome := keyHome
	if runtime.GOOS == "windows" {
		// Git for Windows ships MSYS GnuPG, which resolves GNUPGHOME as a
		// POSIX path. Native Windows GnuPG uses the original path.
		cygpath := filepath.Join(filepath.Dir(prog), "cygpath.exe")
		if _, err := os.Stat(cygpath); err == nil {
			out, err := exec.Command(cygpath, "-u", keyHome).Output()
			if err != nil {
				t.Fatal(err)
			}
			gpgHome = strings.TrimSpace(string(out))
		}
	}
	t.Cleanup(func() {
		if cmd, err := exec.LookPath("gpgconf"); err == nil {
			_ = exec.Command(cmd, "--homedir", gpgHome, "--kill", "gpg-agent").Run()
		}
		_ = os.RemoveAll(keyHome)
	})
	t.Setenv("GNUPGHOME", gpgHome)
	if out, err := exec.Command(prog, "--batch", "--pinentry-mode", "loopback", "--passphrase", "", "--quick-gen-key", "Test <test@example.com>", "ed25519", "sign", "1d").CombinedOutput(); err != nil {
		t.Fatal(string(out), err)
	}
	dir, c := initTestRepo(t)
	runRawGit(t, dir, "config", "commit.gpgsign", "true")
	runRawGit(t, dir, "config", "user.signingkey", "test@example.com")
	runRawGit(t, dir, "config", "gpg.program", prog)
	sha := writeCommit(t.Context(), t, c, dir, "a", "gpg")
	testSignedCommit(t, dir, sha)
	det, err := c.VerifyCommitSignature(context.Background(), dir, sha)
	if err != nil || det == nil || det.Status != "verified" || det.Fingerprint == "" {
		t.Fatal(err, det)
	}
}

func TestSigningFailureRetainsStagedWorkAndAbortsRebase(t *testing.T) {
	ctx := context.Background()
	dir, c := initTestRepo(t)
	base := writeCommit(t.Context(), t, c, dir, "a", "base")
	writeCommit(t.Context(), t, c, dir, "a", "main change")
	runRawGit(t, dir, "checkout", "-b", "topic", base)
	head := writeCommit(t.Context(), t, c, dir, "b", "topic change")
	runRawGit(t, dir, "config", "commit.gpgsign", "true")
	runRawGit(t, dir, "config", "gpg.format", "openpgp")
	runRawGit(t, dir, "config", "gpg.program", filepath.Join(t.TempDir(), "missing-program"))
	if err := os.WriteFile(filepath.Join(dir, "b"), []byte("staged"), 0600); err != nil {
		t.Fatal(err)
	}
	runRawGit(t, dir, "add", "b")
	before := runRawGit(t, dir, "diff", "--cached")
	_, err := c.Commit(ctx, dir, "must fail")
	assertErrCode(t, err, errcodes.GitSigningFailed)
	if got := runRawGit(t, dir, "diff", "--cached"); got != before || runRawGit(t, dir, "rev-parse", "HEAD") != head {
		t.Fatal("signing failure changed index or HEAD", got)
	}
	runRawGit(t, dir, "restore", "--source=HEAD", "--staged", "--worktree", "b")
	_, err = c.RebaseBranch(ctx, dir, "main")
	assertErrCode(t, err, errcodes.GitSigningFailed)
	if runRawGit(t, dir, "rev-parse", "HEAD") != head || c.IsRebaseInProgress(ctx, dir) || runRawGit(t, dir, "status", "--porcelain") != "" {
		t.Fatal("signing failure left rebase changes")
	}
	for _, op := range []string{"cherry-pick", "revert", "merge"} {
		t.Run(op, func(t *testing.T) {
			var err error
			switch op {
			case "cherry-pick":
				err = c.CherryPickCommit(ctx, dir, "main")
			case "revert":
				err = c.RevertCommit(ctx, dir, "HEAD")
			case "merge":
				_, err = c.MergeBranch(ctx, dir, "main", true)
			}
			assertErrCode(t, err, errcodes.GitSigningFailed)
			if runRawGit(t, dir, "rev-parse", "HEAD") != head || runRawGit(t, dir, "status", "--porcelain") != "" {
				t.Fatal("failed signing changed HEAD/index/worktree")
			}
		})
	}
	runRawGit(t, dir, "config", "commit.gpgsign", "false")
	unsigned := writeCommit(t.Context(), t, c, dir, "b", "unsigned")
	if strings.Contains(runRawGit(t, dir, "cat-file", "-p", unsigned), "\ngpgsig ") {
		t.Fatal("expected unsigned commit")
	}
}

// A literal SSH public key delegates to an existing agent just as the CLI does.
func TestSSHSigningLiteralPublicKey(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("test uses a private Unix ssh-agent socket")
	}
	agent, err := exec.LookPath("ssh-agent")
	if err != nil {
		t.Skip("ssh-agent unavailable")
	}
	add, err := exec.LookPath("ssh-add")
	if err != nil {
		t.Skip("ssh-add unavailable")
	}
	out, err := exec.Command(agent, "-s").Output()
	if err != nil {
		t.Skipf("cannot start isolated ssh-agent: %v", err)
	}
	var socket, pid string
	for _, line := range strings.Split(string(out), "\n") {
		name, value, ok := strings.Cut(line, "=")
		if !ok {
			continue
		}
		value, _, _ = strings.Cut(value, ";")
		switch name {
		case "SSH_AUTH_SOCK":
			socket = value
		case "SSH_AGENT_PID":
			pid = value
		}
	}
	if socket == "" || pid == "" {
		t.Fatal("ssh-agent did not provide a private socket and PID")
	}
	t.Setenv("SSH_AUTH_SOCK", socket)
	t.Setenv("SSH_AGENT_PID", pid)
	defer func() { _ = exec.Command(agent, "-k").Run() }()
	dir, c := initTestRepo(t)
	key := testSSHSigning(t, dir)
	public, err := os.ReadFile(key + ".pub")
	if err != nil {
		t.Fatal(err)
	}
	if out, err := exec.Command(add, key).CombinedOutput(); err != nil {
		t.Fatal(err, string(out))
	}
	runRawGit(t, dir, "config", "user.signingkey", "key::"+strings.TrimSpace(string(public)))
	testSignedCommit(t, dir, writeCommit(t.Context(), t, c, dir, "a", "agent key"))
}

func TestSigningFailurePreservesExistingChanges(t *testing.T) {
	ctx := context.Background()
	for _, op := range []string{"merge", "cherry-pick", "revert", "rebase"} {
		for _, mode := range []string{"staged", "unstaged", "partially staged", "untracked"} {
			t.Run(op+"/"+mode, func(t *testing.T) {
				dir, c := initTestRepo(t)
				writeCommit(ctx, t, c, dir, "notes", "base")
				runRawGit(t, dir, "switch", "-c", "topic")
				writeCommit(ctx, t, c, dir, "topic.txt", "topic")
				runRawGit(t, dir, "switch", "main")
				writeCommit(ctx, t, c, dir, "main.txt", "main")
				note := filepath.Join(dir, "notes")
				put := func(path, content string) {
					t.Helper()
					if err := os.WriteFile(path, []byte(content), 0600); err != nil {
						t.Fatal(err)
					}
				}
				if mode == "staged" || mode == "partially staged" {
					put(note, "staged changes")
					runRawGit(t, dir, "add", "notes")
				}
				if mode == "unstaged" || mode == "partially staged" {
					put(note, "worktree changes")
				}
				untracked := filepath.Join(dir, "new.txt")
				put(untracked, "private draft")
				snapshot := func() string {
					return strings.Join([]string{runRawGit(t, dir, "rev-parse", "HEAD"), runRawGit(t, dir, "write-tree"), runRawGit(t, dir, "diff", "--binary"), runRawGit(t, dir, "status", "--porcelain")}, "\n")
				}
				before := snapshot()
				runRawGit(t, dir, "config", "commit.gpgsign", "true")
				runRawGit(t, dir, "config", "gpg.format", "openpgp")
				runRawGit(t, dir, "config", "gpg.program", filepath.Join(t.TempDir(), "missing-signer"))
				var err error
				switch op {
				case "merge":
					_, err = c.MergeBranch(ctx, dir, "topic", true)
				case "cherry-pick":
					err = c.CherryPickCommit(ctx, dir, "topic")
				case "revert":
					err = c.RevertCommit(ctx, dir, "HEAD")
				case "rebase":
					_, err = c.RebaseBranch(ctx, dir, "topic")
				}
				if err == nil {
					t.Fatal("operation unexpectedly succeeded")
				}
				if mode == "untracked" || (mode == "unstaged" && op != "rebase") {
					assertErrCode(t, err, errcodes.GitSigningFailed)
				}
				if after := snapshot(); after != before {
					t.Fatalf("repository changed after failure\nbefore: %s\nafter: %s", before, after)
				}
				if raw, err := os.ReadFile(untracked); err != nil || string(raw) != "private draft" {
					t.Fatal("lost untracked file", err)
				}
			})
		}
	}
}
