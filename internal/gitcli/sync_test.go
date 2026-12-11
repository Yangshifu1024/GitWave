package gitcli

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"slices"
	"testing"
	"time"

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
	if !errors.As(err, &appErr) || appErr == nil || appErr.Kind != domain.ErrKindCredential || appErr.Code != errcodes.GitPushAuthFailed {
		t.Fatalf("credential inside cycle = %v, want %s", err, errcodes.GitPushAuthFailed)
	}
	if appErr == cred || appErr.Cause != nil || cred.Cause != outer { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatal("unsafe cause was not detached without mutating the original credential")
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
	if _, ok := err.(*detachedCauseError); ok || (err != nil && err.Error() == "git error chain cycle") { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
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
	if typedNil.Unwrap() != nil || typedNil.FormattedMessage() != "<nil>" || typedNil.Error() != "<nil>" {
		t.Fatal("nil AppError did not return safe fallback values")
	}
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

type nilUnsafeError struct{}

func (*nilUnsafeError) Error() string { panic("nil error message") }
func (*nilUnsafeError) Unwrap() error { panic("nil cause") }

func TestPrepareRunnerErrorPreservesContextBesideTypedNil(t *testing.T) {
	var absent *nilUnsafeError
	for _, tc := range []struct {
		match error
		code  string
	}{
		{context.Canceled, errcodes.GitSyncCancelled},
		{context.DeadlineExceeded, errcodes.GitSyncTimeout},
	} {
		t.Run(tc.code, func(t *testing.T) {
			cred, forwarded := prepareRunnerError(errors.Join(absent, tc.match))
			if cred != nil || !errors.Is(forwarded, tc.match) {
				t.Fatalf("prepared error = %v, %v, want %v", cred, forwarded, tc.match)
			}
			assertNotCredential(t, ClassifyGitError("push", oscommands.Result{}, forwarded), tc.code)
		})
	}
}

func TestPrepareRunnerErrorPreservesTypedNilIndexLockRetry(t *testing.T) {
	var absent *domain.AppError
	locked := domain.NewProtocolError(errcodes.GitIndexLocked, "index.lock already exists").WithCause(absent)
	wrapped := fmt.Errorf("push retry: %w", locked)
	_, forwarded := prepareRunnerError(wrapped)
	if forwarded == nil || forwarded.Error() != wrapped.Error() {
		t.Fatalf("diagnostic = %v, want %v", forwarded, wrapped)
	}
	attempts := 0
	err := retryIndexLockWithBackoffs(context.Background(), []time.Duration{0}, func() error {
		attempts++
		if attempts == 1 {
			return forwarded
		}
		return nil
	})
	if err != nil || attempts != 2 {
		t.Fatalf("retry returned %v after %d attempts, want success on second attempt", err, attempts)
	}
}

type projectedAppError struct{ app *domain.AppError }

func (e *projectedAppError) Error() string { return "projected app error" }
func (e *projectedAppError) As(target any) bool {
	if app, ok := target.(**domain.AppError); ok {
		*app = e.app
		return true
	}
	return false
}

func TestCredentialWalkHonorsCustomAsAndDetachesItsCause(t *testing.T) {
	cred := domain.NewCredentialError(errcodes.GitFetchAuthFailed, "credentials required")
	projected := &projectedAppError{app: cred}
	if got := credentialAppError(projected); got != cred {
		t.Fatalf("custom As credential = %v, want original %v", got, cred)
	}
	var absent *nilUnsafeError
	cred = cred.WithCause(absent)
	got := credentialAppError(projected)
	if got == nil || got == cred || got.Code != cred.Code || got.Message != cred.Message || got.Cause != nil {
		t.Fatalf("custom As credential reused a damaged cause: %v", got)
	}
	if cred.Cause != absent { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatal("original cause was overwritten")
	}
}

type countedJoin struct {
	cause error
	calls *int
}

func (*countedJoin) Error() string { return "shared causes" }
func (j *countedJoin) Unwrap() []error {
	(*j.calls)++
	return []error{j.cause, j.cause}
}

func TestPrepareRunnerErrorVisitsSharedCausesOnce(t *testing.T) {
	const depth = 20
	calls := 0
	root := context.Canceled
	for range depth {
		root = &countedJoin{cause: root, calls: &calls}
	}
	cred, forwarded := prepareRunnerError(root)
	if cred != nil || !errors.Is(forwarded, context.Canceled) || errors.Is(forwarded, context.DeadlineExceeded) {
		t.Fatalf("shared cause = %v, %v, want cancellation", cred, forwarded)
	}
	if calls != depth {
		t.Fatalf("unwrap visits = %d, want %d", calls, depth)
	}
}

func TestReturnedCredentialDoesNotExposeSharedCauseGraph(t *testing.T) {
	const depth = 20
	calls := 0
	cause := context.Canceled
	for range depth {
		cause = &countedJoin{cause: cause, calls: &calls}
	}
	source := domain.NewCredentialError(errcodes.GitPushAuthFailed, "credentials required").WithCause(cause)
	cred, other := prepareRunnerError(source)
	if cred == nil || cred == source || cred.Code != source.Code || cred.Cause == cause || other != nil { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatalf("prepared credential = %v, %v, want credential with a detached cause", cred, other)
	}
	before := calls
	if !errors.Is(cred, context.Canceled) || errors.Is(cred, context.DeadlineExceeded) || calls != before {
		t.Fatal("credential matching lost cancellation or traversed the original cause graph")
	}
	if source.Cause != cause { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatal("original credential cause was overwritten")
	}
}

func TestPrepareRunnerErrorPreservesFmtMessageWithSharedTypedNil(t *testing.T) {
	var absent *domain.AppError
	calls := 0
	shared := &countedJoin{cause: absent, calls: &calls}
	for _, wrapped := range []error{
		fmt.Errorf("single outer diagnostic: %w", &joinErr{errs: []error{shared, shared}}),
		fmt.Errorf("multiple outer diagnostics: %w and %w", shared, shared),
	} {
		cred, forwarded := prepareRunnerError(wrapped)
		if cred != nil || forwarded == nil || forwarded.Error() != wrapped.Error() {
			t.Fatalf("diagnostic = %v, %v, want %v", cred, forwarded, wrapped)
		}
	}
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

func TestProgressWriterSplitAndReentrant(t *testing.T) {
	w := progressStderrWriter{buf: new(bytes.Buffer)}
	var percents []int
	w.progress = func(_ string, pct int, _ string) {
		percents = append(percents, pct)
		if pct == 25 {
			_, _ = w.Write([]byte("Done: 100%\n"))
		}
	}
	_, _ = w.Write([]byte("Fetch: 2"))
	_, _ = w.Write([]byte("5%\r\nFetch: 50%\r"))
	_, _ = w.Write([]byte("End: 75%"))
	w.Flush()
	if !slices.Equal(percents, []int{25, 50, 100, 75}) || w.buf.String() != "Fetch: 25%\r\nFetch: 50%\rDone: 100%\nEnd: 75%" {
		t.Fatalf("progress %v stderr %q", percents, w.buf)
	}
}
