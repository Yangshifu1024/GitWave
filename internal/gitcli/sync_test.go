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

type joinErr struct {
	errs []error
}

func (j *joinErr) Error() string { return "join" }

func (j *joinErr) Unwrap() []error { return j.errs }

type cycleWrap struct{ next error }

func (c *cycleWrap) Error() string { return "cycle" }

func (c *cycleWrap) Unwrap() error { return c.next }

type sliceErr struct {
	parts []string
	cause error
}

func (e sliceErr) Error() string { return "slice" }

func (e sliceErr) Unwrap() error { return e.cause }

func TestDeleteRemoteTagWrapperCycleReturns(t *testing.T) {
	left := &cycleWrap{}
	right := &cycleWrap{}
	left.next = right
	right.next = left

	err := deleteRemoteTagWith(t, left)
	assertNotCredential(t, err, errcodes.GitDeleteRemoteTagFailed)
}

func TestDeleteRemoteTagAppErrorCycleReturns(t *testing.T) {
	loop := domain.NewProtocolError(errcodes.GitError, "loop")
	loop = loop.WithCause(loop)
	err := deleteRemoteTagWith(t, loop)
	assertNotCredential(t, err, errcodes.GitDeleteRemoteTagFailed)

	cred := domain.NewCredentialError(errcodes.GitPushAuthFailed, "Authentication failed")
	outer := domain.NewUnknownError(errcodes.GitError, "loop").WithCause(cred)
	cred = cred.WithCause(outer)
	err = deleteRemoteTagWith(t, outer)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr != cred || appErr.Kind != domain.ErrKindCredential || appErr.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("credential inside cycle = %v, want %s", err, errcodes.GitPushAuthFailed)
	}
}

func TestCredentialWalkNonComparableErrorReturns(t *testing.T) {
	proto := domain.NewProtocolError(errcodes.GitError, "bad")
	current := sliceErr{parts: []string{"x"}, cause: proto}
	_ = proto.WithCause(current)

	if cred := credentialAppError(current); cred != nil {
		t.Fatalf("non-comparable chain = %v, want no credential", cred)
	}
	assertNotCredential(t, deleteRemoteTagWith(t, current), errcodes.GitDeleteRemoteTagFailed)
}

func assertNotCredential(t *testing.T, err error, code string) {
	t.Helper()
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr == nil || appErr.Kind == domain.ErrKindCredential || appErr.Code != code {
		t.Fatalf("error = %v, want non-credential %s", err, code)
	}
}

func TestDeleteRemoteTagLongPointerChainKeepsCredential(t *testing.T) {
	cred := domain.NewCredentialError(errcodes.GitPushAuthFailed, "Authentication failed")
	var wrapped error = cred
	for range 70 {
		wrapped = &cycleWrap{next: wrapped}
	}
	err := deleteRemoteTagWith(t, wrapped)
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr != cred || appErr.Kind != domain.ErrKindCredential || appErr.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("long pointer chain = %v, want %s", err, errcodes.GitPushAuthFailed)
	}
}

func TestDeleteRemoteTagSharedCauseIsCancellation(t *testing.T) {
	left := &cycleWrap{next: context.Canceled}
	right := &cycleWrap{next: context.Canceled}
	err := deleteRemoteTagWith(t, &joinErr{errs: []error{left, right}})
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("shared cause = %v, want context.Canceled", err)
	}
	if _, ok := err.(*detachedCauseError); ok || (err != nil && err.Error() == "git error chain cycle") {
		t.Fatalf("shared cause was detached as a cycle: %v", err)
	}
}

func TestDeleteRemoteTagWrappedTypedNilDoesNotPanic(t *testing.T) {
	var typedNil *domain.AppError
	err := deleteRemoteTagWith(t, &cycleWrap{next: typedNil})
	if isErrIndexLocked(err) {
		t.Fatalf("wrapped typed nil = %v, treated as GitIndexLocked", err)
	}
	assertNotCredential(t, err, errcodes.GitDeleteRemoteTagFailed)

	cred := domain.NewCredentialError(errcodes.GitPushAuthFailed, "Authentication failed")
	err = deleteRemoteTagWith(t, &joinErr{errs: []error{&cycleWrap{next: typedNil}, cred}})
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr != cred || appErr.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("credential beside typed nil = %v, want %s", err, errcodes.GitPushAuthFailed)
	}
}

func TestTypedNilAppErrorIsNotIndexLocked(t *testing.T) {
	var typedNil *domain.AppError
	if isErrIndexLocked(typedNil) {
		t.Fatal("typed nil AppError was treated as GitIndexLocked")
	}
	if isAuthError(typedNil) {
		t.Fatal("typed nil AppError was treated as a credential error")
	}

	err := deleteRemoteTagWith(t, typedNil)
	if isErrIndexLocked(err) {
		t.Fatalf("typed nil runner error = %v, treated as GitIndexLocked", err)
	}
	assertNotCredential(t, err, errcodes.GitDeleteRemoteTagFailed)
}

func deleteRemoteTagWith(t *testing.T, runErr error) error {
	t.Helper()
	client := newSyncTestClient(t, oscommands.ScriptedResponse{
		Result: oscommands.Result{ExitCode: 128},
		Err:    runErr,
	})
	return client.DeleteRemoteTag(context.Background(), "/repo", "origin", "v1", nil)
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
