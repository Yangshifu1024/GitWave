package ssh

import (
	"context"
	"crypto/sha256"
	"encoding/base64"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func setTestHome(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("HOME", dir)
	t.Setenv("USERPROFILE", dir)
	return dir
}

func TestSSHManagerOperationsWithFakeRunner(t *testing.T) {
	ctx := context.Background()

	// ListKeys parses loaded agent identities even when ~/.ssh scan is absent/isolated.
	setTestHome(t)
	runner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stdout:   []byte("256 SHA256:abcdef123456 alice@work (ED25519)\n"),
			ExitCode: 0,
		},
	})
	mgr := NewManager(runner)
	keys, err := mgr.ListKeys(ctx)
	if err != nil {
		t.Fatalf("ListKeys: %v", err)
	}
	foundLoaded := false
	for _, k := range keys {
		if k.Fingerprint == "SHA256:abcdef123456" && k.Comment == "alice@work" && k.Type == "ED25519" && k.Loaded {
			foundLoaded = true
		}
	}
	if !foundLoaded {
		t.Fatalf("expected loaded ED25519 key in %+v", keys)
	}

	// AddKey rejects .pub public key files without spawning ssh-add
	err = mgr.AddKey(ctx, "/tmp/id_ed25519.pub")
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr.Code != errcodes.SSHKeyPublicFile {
		t.Fatalf("AddKey(.pub) = %v, want %s", err, errcodes.SSHKeyPublicFile)
	}

	// AddKey maps passphrase prompt error
	passRunner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stderr:   []byte("Enter passphrase for /tmp/id_ed25519:"),
			ExitCode: 1,
		},
	})
	err = NewManager(passRunner).AddKey(ctx, "/tmp/id_ed25519")
	if !errors.As(err, &appErr) || appErr.Code != errcodes.SSHKeyPassphrase {
		t.Fatalf("AddKey(passphrase) = %v, want %s", err, errcodes.SSHKeyPassphrase)
	}

	// RemoveKey invokes `ssh-add -d -- <path>`
	rmRunner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{ExitCode: 0},
	})
	if err := NewManager(rmRunner).RemoveKey(ctx, "/tmp/id_ed25519"); err != nil {
		t.Fatalf("RemoveKey: %v", err)
	}
	if len(rmRunner.Recorded) != 1 || len(rmRunner.Recorded[0].Args) != 3 ||
		rmRunner.Recorded[0].Args[0] != "-d" || rmRunner.Recorded[0].Args[1] != "--" || rmRunner.Recorded[0].Args[2] != "/tmp/id_ed25519" {
		t.Fatalf("unexpected RemoveKey invocation: %+v", rmRunner.Recorded)
	}

	// TestConnection recognizes GitHub and GitLab authenticated messages (even with exit code 1 on GitHub)
	ghRunner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stderr:   []byte("Hi alice! You've successfully authenticated, but GitHub does not provide shell access."),
			ExitCode: 1,
		},
	})
	out, ok, err := NewManager(ghRunner).TestConnection(ctx, "github.com", "")
	if err != nil || !ok || out == "" {
		t.Fatalf("TestConnection GitHub = (%q, %v, %v), want ok=true", out, ok, err)
	}

	glRunner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stdout:   []byte("Welcome to GitLab, @alice!"),
			ExitCode: 0,
		},
	})
	_, ok, err = NewManager(glRunner).TestConnection(ctx, "gitlab.com", "git")
	if err != nil || !ok {
		t.Fatalf("TestConnection GitLab = (%v, %v), want ok=true", ok, err)
	}

	// StartWindowsAgentService is a no-op on non-Windows
	if runtime.GOOS != "windows" {
		if err := mgr.StartWindowsAgentService(ctx); err != nil {
			t.Fatalf("StartWindowsAgentService non-windows = %v", err)
		}
	}
}

func TestSSHListKeysWithStatus(t *testing.T) {
	ctx := context.Background()
	setTestHome(t)

	// Exit 0 with identities -> AgentRunning=true and keys parsed
	withKeys := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stdout:   []byte("256 SHA256:xyz789 bob@host (ED25519)\n"),
			ExitCode: 0,
		},
	})
	st, err := NewManager(withKeys).ListKeysWithStatus(ctx)
	if err != nil {
		t.Fatalf("ListKeysWithStatus(0): %v", err)
	}
	if !st.AgentRunning || len(st.Keys) != 1 || !st.Keys[0].Loaded {
		t.Fatalf("unexpected status for exit 0: %+v", st)
	}

	// Exit 1 with "The agent has no identities." -> AgentRunning=true, empty keys
	noKeys := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stderr:   []byte("The agent has no identities.\n"),
			ExitCode: 1,
		},
	})
	st, err = NewManager(noKeys).ListKeysWithStatus(ctx)
	if err != nil {
		t.Fatalf("ListKeysWithStatus(1): %v", err)
	}
	if !st.AgentRunning || len(st.Keys) != 0 {
		t.Fatalf("unexpected status for exit 1 (no identities): %+v", st)
	}

	// Exit 2 with connection refused -> AgentRunning=false
	agentDown := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stderr:   []byte("Could not open a connection to your authentication agent.\n"),
			ExitCode: 2,
		},
	})
	st, err = NewManager(agentDown).ListKeysWithStatus(ctx)
	if err != nil {
		t.Fatalf("ListKeysWithStatus(2): %v", err)
	}
	if st.AgentRunning {
		t.Fatalf("expected AgentRunning=false when agent is disconnected, got %+v", st)
	}
}

func TestSSHListKeysMatchesByFingerprintNotComment(t *testing.T) {
	ctx := context.Background()
	home := setTestHome(t)
	sshDir := filepath.Join(home, ".ssh")
	if err := os.MkdirAll(sshDir, 0o700); err != nil {
		t.Fatalf("MkdirAll: %v", err)
	}

	blobA := []byte("ssh-ed25519-key-blob-alpha")
	blobB := []byte("ssh-ed25519-key-blob-beta")
	b64A := base64.StdEncoding.EncodeToString(blobA)
	b64B := base64.StdEncoding.EncodeToString(blobB)
	sumA := sha256.Sum256(blobA)
	fpA := "SHA256:" + base64.RawStdEncoding.EncodeToString(sumA[:])

	// Both keys share the exact same comment; only key A is loaded in ssh-agent.
	if err := os.WriteFile(filepath.Join(sshDir, "id_a.pub"), []byte("ssh-ed25519 "+b64A+" shared@example.com\n"), 0o600); err != nil {
		t.Fatalf("WriteFile id_a.pub: %v", err)
	}
	if err := os.WriteFile(filepath.Join(sshDir, "id_b.pub"), []byte("ssh-ed25519 "+b64B+" shared@example.com\n"), 0o600); err != nil {
		t.Fatalf("WriteFile id_b.pub: %v", err)
	}

	runner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{
			Stdout:   []byte("256 " + fpA + " shared@example.com (ED25519)\n"),
			ExitCode: 0,
		},
	})
	st, err := NewManager(runner).ListKeysWithStatus(ctx)
	if err != nil {
		t.Fatalf("ListKeysWithStatus: %v", err)
	}
	if len(st.Keys) != 2 {
		t.Fatalf("expected 2 keys, got %+v", st.Keys)
	}
	loadedByName := map[string]bool{}
	for _, k := range st.Keys {
		loadedByName[filepath.Base(k.Path)] = k.Loaded
	}
	if !loadedByName["id_a"] || loadedByName["id_b"] {
		t.Fatalf("expected only id_a loaded (fingerprint match), got %+v", st.Keys)
	}
}

func TestSSHRejectsLeadingDashArguments(t *testing.T) {
	ctx := context.Background()
	runner := oscommands.NewFakeRunner()
	mgr := NewManager(runner)

	if err := mgr.AddKey(ctx, "-D"); err == nil {
		t.Fatalf("expected AddKey('-D') to fail")
	}
	if err := mgr.RemoveKey(ctx, "-D"); err == nil {
		t.Fatalf("expected RemoveKey('-D') to fail")
	}
	if _, _, err := mgr.TestConnection(ctx, "-oProxyCommand=id", "git"); err == nil {
		t.Fatalf("expected TestConnection with leading '-' host to fail")
	}
	if _, _, err := mgr.TestConnection(ctx, "github.com", "-oProxyCommand=id"); err == nil {
		t.Fatalf("expected TestConnection with leading '-' user to fail")
	}
	if len(runner.Recorded) != 0 {
		t.Fatalf("expected no command executed for rejected args, got %+v", runner.Recorded)
	}
}

func TestSSHExpandHome(t *testing.T) {
	home := setTestHome(t)

	if got := expandHome("~"); got != home {
		t.Fatalf("expandHome(~) = %q, want %q", got, home)
	}
	wantSub := filepath.Join(home, "id_ed25519")
	if got := expandHome("~/id_ed25519"); got != wantSub {
		t.Fatalf("expandHome(~/id_ed25519) = %q, want %q", got, wantSub)
	}
	if got := expandHome(`~\id_ed25519`); got != wantSub {
		t.Fatalf("expandHome(~\\id_ed25519) = %q, want %q", got, wantSub)
	}
}
