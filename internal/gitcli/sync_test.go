package gitcli

import (
	"context"
	"errors"
	"fmt"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestDeleteRemoteTagPreservesWrappedCredentialError(t *testing.T) {
	cred := domain.NewCredentialError(errcodes.GitPushAuthFailed, "Authentication failed").
		WithCause(errors.New("exit status 128"))
	wrapped := fmt.Errorf("push --delete refs/tags/v1: %w", cred)
	if !isAuthError(wrapped) {
		t.Fatal("wrapped *domain.AppError with Kind Credential was not detected")
	}
	if isAuthError(fmt.Errorf("push: %w", domain.NewProtocolError(errcodes.GitError, "rejected"))) {
		t.Fatal("wrapped protocol error was detected as a credential error")
	}

	client := newSyncTestClient(t, oscommands.ScriptedResponse{
		Result: oscommands.Result{
			ExitCode: 128,
			Stderr:   []byte("fatal: Authentication failed for 'https://example.com/repo.git/'"),
		},
		Err: wrapped,
	})
	err := client.DeleteRemoteTag(context.Background(), "/repo", "origin", "v1", nil)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) {
		t.Fatalf("DeleteRemoteTag error = %T (%v), want credential AppError", err, err)
	}
	if appErr.Code == errcodes.GitDeleteRemoteTagFailed || appErr.Kind != domain.ErrKindCredential {
		t.Fatalf("DeleteRemoteTag rewrapped credential error as %s (%s)", appErr.Code, appErr.Kind)
	}
	if appErr.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("code = %s, want %s", appErr.Code, errcodes.GitPushAuthFailed)
	}

	classified := newSyncTestClient(t, oscommands.ScriptedResponse{
		Result: oscommands.Result{
			ExitCode: 128,
			Stderr:   []byte("fatal: Authentication failed for 'https://example.com/repo.git/'"),
		},
	})
	err = classified.DeleteRemoteTag(context.Background(), "/repo", "origin", "v1", nil)
	if !errors.As(err, &appErr) || appErr.Kind != domain.ErrKindCredential || appErr.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("stderr auth failure = %v, want %s", err, errcodes.GitPushAuthFailed)
	}

	plainText := errors.New("authentication failed")
	if isAuthError(plainText) {
		t.Fatal("plain error text was treated as a credential AppError")
	}
	plain := newSyncTestClient(t, oscommands.ScriptedResponse{
		Result: oscommands.Result{ExitCode: 128},
		Err:    plainText,
	})
	err = plain.DeleteRemoteTag(context.Background(), "/repo", "origin", "v1", nil)
	if !errors.As(err, &appErr) || appErr.Kind == domain.ErrKindCredential || appErr.Code != errcodes.GitDeleteRemoteTagFailed {
		t.Fatalf("plain auth wording = %v, want %s", err, errcodes.GitDeleteRemoteTagFailed)
	}

	generic := newSyncTestClient(t, oscommands.ScriptedResponse{
		Result: oscommands.Result{
			ExitCode: 1,
			Stderr:   []byte("error: failed to push some refs to 'https://example.com/repo.git/'"),
		},
	})
	err = generic.DeleteRemoteTag(context.Background(), "/repo", "origin", "v1", nil)
	if !errors.As(err, &appErr) || appErr.Code != errcodes.GitDeleteRemoteTagFailed {
		t.Fatalf("non-auth delete = %v, want %s", err, errcodes.GitDeleteRemoteTagFailed)
	}
}

func TestDeleteRemoteTagUnwrapsWithCauseCredentialError(t *testing.T) {
	cred := domain.NewCredentialError(errcodes.GitPushAuthFailed, "Authentication failed")
	outer := domain.NewUnknownError(errcodes.GitError, "push failed").WithCause(
		fmt.Errorf("remote: %w", cred),
	)
	if !isAuthError(outer) {
		t.Fatal("credential AppError under WithCause was not detected")
	}

	client := newSyncTestClient(t, oscommands.ScriptedResponse{
		Result: oscommands.Result{ExitCode: 128},
		Err:    outer,
	})
	err := client.DeleteRemoteTag(context.Background(), "/repo", "origin", "v1", nil)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) {
		t.Fatalf("DeleteRemoteTag error = %T (%v), want credential AppError", err, err)
	}
	if appErr != cred || appErr.Kind != domain.ErrKindCredential || appErr.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("DeleteRemoteTag = kind %s code %s, want original credential %s", appErr.Kind, appErr.Code, errcodes.GitPushAuthFailed)
	}

	branchErr := client.DeleteRemoteBranch(context.Background(), "/repo", "origin", "feature", nil)
	var branchApp *domain.AppError
	if !errors.As(branchErr, &branchApp) || branchApp != cred || branchApp.Kind != domain.ErrKindCredential || branchApp.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("DeleteRemoteBranch = %v, want original credential error", branchErr)
	}
}

func newSyncTestClient(t *testing.T, resp oscommands.ScriptedResponse) *GitClient {
	t.Helper()
	client, err := NewClient(ClientOptions{
		GitBinary: "git",
		Runner:    oscommands.NewFakeRunner(resp),
	})
	if err != nil {
		t.Fatalf("NewClient: %v", err)
	}
	t.Cleanup(func() { _ = client.Close() })
	return client
}
