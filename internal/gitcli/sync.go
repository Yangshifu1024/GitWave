package gitcli

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"reflect"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/askpass"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

const defaultSyncTimeout = 5 * time.Minute

// FetchOptions configures Fetch.
type FetchOptions struct {
	Remote   string
	Prune    bool
	Progress ProgressFunc
	AskPass  AskPassHandler
	Timeout  time.Duration
}

// PullOptions configures Pull.
type PullOptions struct {
	Remote    string
	Branch    string
	Rebase    bool
	FFOnly    bool
	AutoStash bool
	Progress  ProgressFunc
	AskPass   AskPassHandler
	Timeout   time.Duration
}

// PushOptions configures Push.
type PushOptions struct {
	Remote            string
	Branch            string
	ForceWithLease    bool
	ExpectedRemoteOID string
	FollowTags        bool
	SetUpstream       bool
	Progress          ProgressFunc
	AskPass           AskPassHandler
	Timeout           time.Duration
}

// PushOutcome summarizes the result of Push.
type PushOutcome struct {
	Pushed bool `json:"pushed"`
}

// ParseProgressLine parses a single Git `--progress` line such as `Receiving objects:  42% (10/24)`.
func ParseProgressLine(line string) (phase string, percent int, ok bool) {
	trimmed := strings.TrimSpace(line)
	if trimmed == "" {
		return "", 0, false
	}
	colonIdx := strings.IndexByte(trimmed, ':')
	if colonIdx <= 0 {
		return "", 0, false
	}
	phase = strings.TrimSpace(trimmed[:colonIdx])
	rest := trimmed[colonIdx+1:]
	pctIdx := strings.IndexByte(rest, '%')
	if pctIdx <= 0 {
		return "", 0, false
	}
	// Walk backward from '%' to extract digits.
	start := pctIdx
	for start > 0 && rest[start-1] >= '0' && rest[start-1] <= '9' {
		start--
	}
	if start == pctIdx {
		return "", 0, false
	}
	pct, err := strconv.Atoi(rest[start:pctIdx])
	if err != nil {
		return "", 0, false
	}
	return phase, pct, true
}

// Fetch fetches updates from opts.Remote (defaults to "origin" or all).
func (c *GitClient) Fetch(ctx context.Context, repoPath string, opts FetchOptions) error {
	args := []string{"fetch", "--progress"}
	if opts.Prune {
		args = append(args, "--prune")
	}
	if strings.TrimSpace(opts.Remote) != "" {
		args = append(args, opts.Remote)
	}
	_, err := c.runStreamingNetworkOp(ctx, repoPath, "fetch", opts.Timeout, opts.Progress, opts.AskPass, args...)
	return err
}

// Pull pulls changes from opts.Remote / opts.Branch, supporting rebase, ff-only, and auto-stash.
func (c *GitClient) Pull(ctx context.Context, repoPath string, opts PullOptions) error {
	remote := strings.TrimSpace(opts.Remote)
	if remote == "" {
		return domain.NewProtocolError(errcodes.GitSyncRemoteRequired, "Set a remote for this branch before syncing.")
	}
	branch := strings.TrimSpace(opts.Branch)
	if branch == "" {
		cur, ok := c.currentBranchName(ctx, repoPath)
		if !ok {
			return domain.NewProtocolError(errcodes.GitPullDetachedHead, "Cannot pull while HEAD is detached")
		}
		branch = cur
	}

	stashedOID := ""
	if opts.AutoStash {
		staged, unstaged, untracked, err := c.ClassifyDirty(ctx, repoPath)
		if err != nil {
			return err
		}
		if staged || unstaged || untracked {
			oid, err := c.SaveStash(ctx, repoPath, "gitwave-pull-autostash", true)
			if err != nil {
				return err
			}
			stashedOID = oid
		}
	}

	args := []string{"pull", "--progress"}
	if opts.Rebase {
		args = append(args, "--rebase")
	} else if opts.FFOnly {
		args = append(args, "--ff-only")
	}
	args = append(args, remote, branch)

	_, pullErr := c.runStreamingNetworkOp(ctx, repoPath, "pull", opts.Timeout, opts.Progress, opts.AskPass, args...)
	if pullErr != nil {
		if stashedOID != "" {
			if restoreErr := c.PopStash(ctx, repoPath, 0); restoreErr != nil {
				return domain.NewProtocolErrorWith(
					errcodes.GitStashRestoreFailed,
					fmt.Sprintf("%v; the stash could not be restored and was kept", pullErr),
					domain.ErrorParam{Key: "error", Value: pullErr.Error()},
				).WithCause(pullErr)
			}
		}
		return pullErr
	}

	if stashedOID != "" {
		if popErr := c.PopStash(ctx, repoPath, 0); popErr != nil {
			return domain.NewProtocolErrorWith(
				errcodes.GitStashReapplyFailed,
				fmt.Sprintf("Pull completed, but the stash could not be reapplied: %v", popErr),
				domain.ErrorParam{Key: "error", Value: popErr.Error()},
			).WithCause(popErr)
		}
	}
	return nil
}

// Push pushes the branch to opts.Remote, enforcing `--force-with-lease` when requested.
func (c *GitClient) Push(ctx context.Context, repoPath string, opts PushOptions) (PushOutcome, error) {
	remote := strings.TrimSpace(opts.Remote)
	if remote == "" {
		return PushOutcome{}, domain.NewProtocolError(errcodes.GitSyncRemoteRequired, "Set a remote for this branch before syncing.")
	}
	branch := strings.TrimSpace(opts.Branch)
	if branch == "" {
		cur, ok := c.currentBranchName(ctx, repoPath)
		if !ok {
			return PushOutcome{}, domain.NewProtocolError(errcodes.GitPushDetachedHead, "Cannot push while HEAD is detached")
		}
		branch = cur
	}

	args := []string{"push", "--progress"}
	if opts.ForceWithLease {
		if opts.ExpectedRemoteOID != "" {
			args = append(args, fmt.Sprintf("--force-with-lease=refs/heads/%s:%s", branch, opts.ExpectedRemoteOID))
		} else {
			args = append(args, "--force-with-lease")
		}
	}
	if opts.FollowTags {
		args = append(args, "--follow-tags")
	}
	if opts.SetUpstream {
		args = append(args, "--set-upstream")
	}
	args = append(args, remote, branch)

	res, err := c.runStreamingNetworkOp(ctx, repoPath, "push", opts.Timeout, opts.Progress, opts.AskPass, args...)
	if err != nil {
		return PushOutcome{}, err
	}
	upToDate := strings.Contains(strings.ToLower(string(res.Stderr)), "everything up-to-date")
	return PushOutcome{Pushed: !upToDate}, nil
}

// DeleteRemoteBranch deletes a branch on remote (`git push <remote> --delete <branch>`).
func (c *GitClient) DeleteRemoteBranch(ctx context.Context, repoPath, remote, branch string, askPass AskPassHandler) error {
	_, err := c.runStreamingNetworkOp(
		ctx, repoPath, "push", 0, nil, askPass,
		"push", remote, "--delete", "refs/heads/"+branch,
	)
	if cred := credentialAppError(err); cred != nil {
		return cred
	}
	if err != nil {
		return domain.NewProtocolErrorWith(
			errcodes.GitDeleteRemoteBranchFailed,
			err.Error(),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return nil
}

// DeleteRemoteTag deletes a tag on remote (`git push <remote> --delete refs/tags/<tag>`).
func (c *GitClient) DeleteRemoteTag(ctx context.Context, repoPath, remote, tag string, askPass AskPassHandler) error {
	_, err := c.runStreamingNetworkOp(
		ctx, repoPath, "push", 0, nil, askPass,
		"push", remote, "--delete", "refs/tags/"+tag,
	)
	if cred := credentialAppError(err); cred != nil {
		return cred
	}
	if err != nil {
		return domain.NewProtocolErrorWith(
			errcodes.GitDeleteRemoteTagFailed,
			err.Error(),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return nil
}

// detachedCauseError preserves the matches used by classification and retry
// without exposing a malformed or repeatedly shared cause chain.
type detachedCauseError struct {
	msg      string
	app      *domain.AppError
	canceled bool
	deadline bool
}

func (e *detachedCauseError) Error() string { return e.msg }

func (e *detachedCauseError) As(target any) bool {
	app, ok := target.(**domain.AppError)
	if !ok || e.app == nil {
		return false
	}
	*app = e.app
	return true
}

func (e *detachedCauseError) Is(target error) bool {
	return (e.canceled && target == context.Canceled) ||
		(e.deadline && target == context.DeadlineExceeded)
}

func isTypedNil(err error) bool {
	v := reflect.ValueOf(err)
	switch v.Kind() {
	case reflect.Chan, reflect.Func, reflect.Interface, reflect.Map, reflect.Pointer, reflect.Slice:
		return v.IsNil()
	default:
		return false
	}
}

const maxUntrackedSteps = 64

type causeInspection struct {
	credential *domain.AppError
	firstApp   *domain.AppError
	leaf       error
	cyclic     bool
	truncated  bool
	typedNil   bool
	shared     bool
	canceled   bool
	deadline   bool
}

type causeVisit struct {
	untracked int
	wraps     bool
}

// walkCause calls only shallow As and Is matches. Pointer identity on the
// active path detects cycles. A finished visit can be reused when the next
// path has no more budget for untracked values than the previous path.
func walkCause(err error) causeInspection {
	var found causeInspection
	path := make(map[error]struct{})
	done := make(map[error]causeVisit)
	var walk func(error, int)
	walk = func(err error, untracked int) {
		if err == nil {
			return
		}
		if isTypedNil(err) {
			found.typedNil = true
			return
		}
		wraps := false
		// Only pointer errors enter the maps. Pointer values are comparable
		// even when a value of their element type is not.
		if reflect.TypeOf(err).Kind() == reflect.Pointer {
			if _, active := path[err]; active {
				found.cyclic = true
				return
			}
			if visit, visited := done[err]; visited && visit.untracked <= untracked {
				found.shared = found.shared || visit.wraps
				return
			}
			path[err] = struct{}{}
			defer func() {
				delete(path, err)
				done[err] = causeVisit{untracked: untracked, wraps: wraps}
			}()
		} else {
			if untracked >= maxUntrackedSteps {
				found.truncated = true
				return
			}
			untracked++
		}

		app, matched := err.(*domain.AppError) //nolint:errorlint // Inspect this node only; this bounded walk handles cycles and shared causes.
		if !matched {
			if as, ok := err.(interface{ As(any) bool }); ok {
				matched = as.As(&app)
			}
		}
		if matched {
			if app == nil {
				found.typedNil = true
			} else {
				if found.firstApp == nil {
					found.firstApp = app
				}
				if found.credential == nil && app.Kind == domain.ErrKindCredential {
					found.credential = app
				}
			}
		}

		found.canceled = found.canceled || err == context.Canceled         //nolint:errorlint // Inspect this node only; this bounded walk handles cycles and shared causes.
		found.deadline = found.deadline || err == context.DeadlineExceeded //nolint:errorlint // Inspect this node only; this bounded walk handles cycles and shared causes.
		if is, ok := err.(interface{ Is(error) bool }); ok {
			found.canceled = found.canceled || is.Is(context.Canceled)
			found.deadline = found.deadline || is.Is(context.DeadlineExceeded)
		}

		switch u := err.(type) { //nolint:errorlint // Inspect this node only; this bounded walk handles cycles and shared causes.
		case interface{ Unwrap() error }:
			next := u.Unwrap()
			wraps = next != nil
			walk(next, untracked)
		case interface{ Unwrap() []error }:
			nexts := u.Unwrap()
			wraps = len(nexts) != 0
			for _, next := range nexts {
				walk(next, untracked)
			}
		}
		if !wraps && found.leaf == nil {
			found.leaf = err
		}
	}
	walk(err, 0)
	return found
}

func safeCredential(cred *domain.AppError) *domain.AppError {
	if cred == nil || cred.Cause == nil {
		return cred
	}
	// A custom As method can project an AppError outside the original chain.
	cause := walkCause(cred.Cause)
	invalid := cause.cyclic || cause.truncated || cause.typedNil
	if !invalid && !cause.shared {
		return cred
	}
	copy := *cred
	if invalid {
		copy.Cause = nil
	} else {
		copy.Cause = detachRunnerCause(cred.Cause, cause)
	}
	return &copy
}

// fmt.Errorf stores the formatted message in its single- and multi-cause
// wrappers. Unlike errors.Join, their Error methods do not walk the causes.
var (
	fmtSingleCause = reflect.TypeOf(fmt.Errorf("%w", context.Canceled))
	fmtMultiCause  = reflect.TypeOf(fmt.Errorf("%w and %w", context.Canceled, context.DeadlineExceeded))
)

func runnerErrorMessage(err error) (msg string) {
	defer func() {
		if recover() != nil {
			msg = ""
		}
	}()
	return err.Error()
}

func detachRunnerCause(err error, found causeInspection) error {
	var msg string
	typ := reflect.TypeOf(err)
	_, structured := err.(*domain.AppError) //nolint:errorlint // Inspect this node only; this bounded walk handles cycles and shared causes.
	if !found.shared || structured || typ == fmtSingleCause || typ == fmtMultiCause {
		msg = runnerErrorMessage(err)
	}
	if msg == "" && found.leaf != nil {
		msg = runnerErrorMessage(found.leaf)
	}
	if msg == "" {
		msg = "git runner error"
	}

	detached := &detachedCauseError{msg: msg, canceled: found.canceled, deadline: found.deadline}
	if found.firstApp != nil {
		app := *found.firstApp
		app.Cause = nil
		detached.app = &app
	}
	return detached
}

// prepareRunnerError keeps normal runner errors intact. It treats a typed nil
// as absent during matching and detaches cycles before downstream traversal.
func prepareRunnerError(err error) (cred *domain.AppError, forwarded error) {
	if err == nil || isTypedNil(err) {
		return nil, nil
	}
	found := walkCause(err)
	if found.credential != nil {
		return safeCredential(found.credential), nil
	}
	if found.cyclic {
		return nil, &detachedCauseError{msg: "git error chain cycle"}
	}
	if found.truncated {
		return nil, &detachedCauseError{msg: "git error chain too deep"}
	}
	if !found.typedNil && !found.shared {
		return nil, err
	}
	return nil, detachRunnerCause(err, found)
}

// credentialAppError finds an inner credential without letting an outer
// AppError stop the walk.
func credentialAppError(err error) *domain.AppError {
	return safeCredential(walkCause(err).credential)
}

func isAuthError(err error) bool {
	return credentialAppError(err) != nil
}

func (c *GitClient) runStreamingNetworkOp(
	ctx context.Context,
	repoPath string,
	op string,
	timeout time.Duration,
	progress ProgressFunc,
	askPass AskPassHandler,
	args ...string,
) (oscommands.Result, error) {
	if timeout <= 0 {
		timeout = defaultSyncTimeout
	}

	var broker *askpass.Broker
	var extraEnv []string
	allowInteractive := false
	if askPass != nil {
		exe, err := os.Executable()
		if err == nil {
			b, bErr := askpass.StartBroker(ctx, func(bCtx context.Context, req askpass.Request) (string, error) {
				return askPass(bCtx, AskPassRequest{
					Prompt:   req.Prompt,
					IsSecret: req.IsSecret,
				})
			})
			if bErr == nil {
				broker = b
				extraEnv = b.Env(exe)
				allowInteractive = true
				defer func() { _ = broker.Close() }() //nolint:contextcheck // Broker shutdown must complete after the caller is canceled.
			}
		}
	}

	key := c.lockKey(ctx, repoPath)
	var res oscommands.Result
	var surfaced *domain.AppError
	err := c.locker.WithWriteLock(ctx, key, func() error {
		return RetryIndexLock(ctx, func() error {
			spec := c.builder.Build(repoPath, false, allowInteractive, args...)
			spec.Timeout = timeout
			if len(extraEnv) > 0 {
				spec.Env = oscommands.MergeEnv(spec.Env, extraEnv...)
			}
			var outBuf, errBuf bytes.Buffer
			pw := &progressStderrWriter{
				buf:      &errBuf,
				progress: progress,
			}
			start := time.Now()
			code, runErr := c.runner.RunStream(ctx, spec, &outBuf, pw)
			pw.Flush()
			res = oscommands.Result{
				Stdout:   outBuf.Bytes(),
				Stderr:   errBuf.Bytes(),
				ExitCode: code,
				Duration: time.Since(start),
			}
			cred, runErr := prepareRunnerError(runErr)
			if cred != nil {
				// Keep the credential out of RetryIndexLock and ClassifyGitError.
				// Those paths call errors.As and errors.Is, which loop on a cycle.
				surfaced = cred
				return nil
			}
			if runErr == nil && res.ExitCode != 0 && IsIndexLockError(string(res.Stderr)) {
				return domain.NewProtocolError(errcodes.GitIndexLocked, strings.TrimSpace(string(res.Stderr)))
			}
			return runErr
		})
	})
	if surfaced != nil {
		return res, surfaced
	}
	if cred := credentialAppError(err); cred != nil {
		return res, cred
	}
	if err != nil || res.ExitCode != 0 {
		return res, ClassifyGitError(op, res, err)
	}
	return res, nil
}

type progressStderrWriter struct {
	mu         sync.Mutex
	buf        *bytes.Buffer
	lineBuf    bytes.Buffer
	pending    []string
	delivering bool
	progress   ProgressFunc
}

func (w *progressStderrWriter) Write(p []byte) (int, error) {
	w.mu.Lock()
	_, _ = w.buf.Write(p)
	n := len(p)
	if w.progress != nil {
		for len(p) > 0 {
			i := bytes.IndexAny(p, "\r\n")
			if i < 0 {
				w.lineBuf.Write(p)
				break
			}
			w.lineBuf.Write(p[:i])
			w.queueLine()
			p = p[i+1:]
		}
	}
	w.deliverAndUnlock()
	return n, nil
}

func (w *progressStderrWriter) Flush() {
	w.mu.Lock()
	w.queueLine()
	w.deliverAndUnlock()
}

func (w *progressStderrWriter) queueLine() {
	if w.lineBuf.Len() > 0 {
		w.pending = append(w.pending, w.lineBuf.String())
		w.lineBuf.Reset()
	}
}

// A single writer drains in order, with callbacks outside the buffer lock.
func (w *progressStderrWriter) deliverAndUnlock() {
	if w.delivering || len(w.pending) == 0 {
		w.mu.Unlock()
		return
	}
	w.delivering = true
	for len(w.pending) > 0 {
		lines := w.pending
		w.pending = nil
		w.mu.Unlock()
		for _, raw := range lines {
			if phase, pct, ok := ParseProgressLine(raw); ok {
				w.progress(phase, pct, strings.TrimSpace(raw))
			}
		}
		w.mu.Lock()
	}
	w.delivering = false
	w.mu.Unlock()
}
