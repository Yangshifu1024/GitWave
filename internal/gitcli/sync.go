package gitcli

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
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

// credentialAppError walks err until it finds a credential AppError.
// A non-credential AppError is not a stopping point: the walk continues at
// that error's cause, through further AppError and fmt wrappers.
func credentialAppError(err error) *domain.AppError {
	seen := make(map[*domain.AppError]struct{})
	for err != nil {
		var appErr *domain.AppError
		if !errors.As(err, &appErr) || appErr == nil {
			return nil
		}
		if _, ok := seen[appErr]; ok {
			return nil
		}
		seen[appErr] = struct{}{}
		if appErr.Kind == domain.ErrKindCredential {
			return appErr
		}
		next := appErr.Unwrap()
		if next == nil || next == err {
			return nil
		}
		err = next
	}
	return nil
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
				defer func() { _ = broker.Close() }()
			}
		}
	}

	key := c.lockKey(ctx, repoPath)
	var res oscommands.Result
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
			if runErr == nil && res.ExitCode != 0 && IsIndexLockError(string(res.Stderr)) {
				return domain.NewProtocolError(errcodes.GitIndexLocked, strings.TrimSpace(string(res.Stderr)))
			}
			return runErr
		})
	})
	// Return the credential AppError itself. ClassifyGitError would hide it
	// inside an unknown error when an outer wrapper is not a credential error.
	if cred := credentialAppError(err); cred != nil {
		return res, cred
	}
	if err != nil || res.ExitCode != 0 {
		return res, ClassifyGitError(op, res, err)
	}
	return res, nil
}

type progressStderrWriter struct {
	mu       sync.Mutex
	buf      *bytes.Buffer
	lineBuf  bytes.Buffer
	progress ProgressFunc
}

func (w *progressStderrWriter) Write(p []byte) (int, error) {
	w.mu.Lock()
	defer w.mu.Unlock()
	_, _ = w.buf.Write(p)
	if w.progress != nil {
		for _, b := range p {
			if b == '\r' || b == '\n' {
				w.emitLocked()
			} else {
				_ = w.lineBuf.WriteByte(b)
			}
		}
	}
	return len(p), nil
}

func (w *progressStderrWriter) Flush() {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.progress != nil {
		w.emitLocked()
	}
}

func (w *progressStderrWriter) emitLocked() {
	if w.lineBuf.Len() == 0 {
		return
	}
	raw := w.lineBuf.String()
	w.lineBuf.Reset()
	if phase, pct, ok := ParseProgressLine(raw); ok {
		w.progress(phase, pct, strings.TrimSpace(raw))
	}
}
