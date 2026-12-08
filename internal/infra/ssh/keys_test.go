package ssh

import (
	"context"
	"errors"
	"runtime"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestSSHManagerOperationsWithFakeRunner(t *testing.T) {
	ctx := context.Background()

	// ListKeys parses loaded agent identities even when ~/.ssh scan is absent/isolated.
	t.Setenv("HOME", t.TempDir())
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

	// RemoveKey invokes `ssh-add -d <path>`
	rmRunner := oscommands.NewFakeRunner(oscommands.ScriptedResponse{
		Result: oscommands.Result{ExitCode: 0},
	})
	if err := NewManager(rmRunner).RemoveKey(ctx, "/tmp/id_ed25519"); err != nil {
		t.Fatalf("RemoveKey: %v", err)
	}
	if len(rmRunner.Recorded) != 1 || rmRunner.Recorded[0].Args[0] != "-d" {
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
