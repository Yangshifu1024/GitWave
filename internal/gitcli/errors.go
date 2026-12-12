package gitcli

import (
	"context"
	"errors"
	"strconv"
	"strings"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// ClassifyContextError maps context timeout/cancellation to domain errors.
func ClassifyContextError(err error) error {
	return classifyContextError(err, 0)
}

func classifyContextError(err error, timeout time.Duration) error {
	if errors.Is(err, context.DeadlineExceeded) {
		if timeout <= 0 {
			return domain.NewNetworkError(errcodes.GitSyncTimeout, "git operation timed out").WithCause(err)
		}
		return domain.NewNetworkErrorWith(
			errcodes.GitSyncTimeout,
			"git operation timed out",
			domain.ErrorParam{Key: "seconds", Value: strconv.FormatInt(int64(timeout/time.Second), 10)},
		).WithCause(err)
	}
	if errors.Is(err, context.Canceled) {
		return domain.NewUnknownError(
			errcodes.GitSyncCancelled,
			"git operation cancelled",
		).WithCause(err)
	}
	return domain.NewUnknownErrorWith(
		errcodes.GitError,
		err.Error(),
		domain.ErrorParam{Key: "error", Value: err.Error()},
	).WithCause(err)
}

// ClassifyGitError maps LC_ALL=C Git CLI stderr and process errors into structured AppErrors.
func ClassifyGitError(op string, res oscommands.Result, runErr error) error {
	if runErr != nil {
		if errors.Is(runErr, context.DeadlineExceeded) || errors.Is(runErr, context.Canceled) {
			return ClassifyContextError(runErr)
		}
		return domain.NewUnknownErrorWith(
			errcodes.GitError,
			runErr.Error(),
			domain.ErrorParam{Key: "error", Value: runErr.Error()},
		).WithCause(runErr)
	}

	switch op {
	case "commit", "amend", "merge", "cherry-pick", "revert", "rebase":
		if err := signingFailure(res); err != nil {
			return err
		}
	}
	stderr := strings.TrimSpace(string(res.Stderr))
	if stderr == "" {
		stderr = strings.TrimSpace(string(res.Stdout))
	}
	lower := strings.ToLower(stderr)

	if IsIndexLockError(stderr) {
		return domain.NewProtocolError(errcodes.GitIndexLocked, stderr)
	}
	if strings.Contains(lower, "not a git repository") {
		return domain.NewProtocolErrorWith(
			errcodes.GitNotARepo,
			stderr,
			domain.ErrorParam{Key: "path", Value: ""},
		)
	}
	if strings.Contains(lower, "stale info") || strings.Contains(lower, "stale hook") {
		return domain.NewProtocolError(errcodes.GitPushLeaseStale, stderr)
	}
	if strings.Contains(lower, "non-fast-forward") ||
		(strings.Contains(lower, "[rejected]") && strings.Contains(lower, "fetch first")) {
		return domain.NewProtocolErrorWith(
			errcodes.GitPushNonFastForward,
			stderr,
			domain.ErrorParam{Key: "error", Value: stderr},
		)
	}
	if strings.Contains(lower, "authentication failed") ||
		strings.Contains(lower, "permission denied (publickey)") ||
		strings.Contains(lower, "could not read username") ||
		strings.Contains(lower, "terminal prompts disabled") {
		code := errcodes.GitAuthFailed
		switch op {
		case "fetch":
			code = errcodes.GitFetchAuthFailed
		case "push":
			code = errcodes.GitPushAuthFailed
		case "clone":
			code = errcodes.GitCloneAuthFailed
		}
		return domain.NewCredentialErrorWith(
			code,
			stderr,
			domain.ErrorParam{Key: "error", Value: stderr},
		)
	}
	if strings.Contains(lower, "nothing to commit") || strings.Contains(lower, "nothing added to commit") {
		return domain.NewProtocolError(errcodes.GitNothingToCommit, stderr)
	}
	if strings.Contains(lower, "bad revision") ||
		strings.Contains(lower, "unknown revision") ||
		strings.Contains(lower, "ambiguous argument") {
		return domain.NewProtocolErrorWith(
			errcodes.GitCannotResolveRef,
			stderr,
			domain.ErrorParam{Key: "ref", Value: ""},
			domain.ErrorParam{Key: "error", Value: stderr},
		)
	}
	if op == "branch" && strings.Contains(lower, "is not fully merged") {
		name := extractNotFullyMergedBranchName(stderr)
		return domain.NewProtocolErrorWith(
			errcodes.GitBranchDeleteNotMerged,
			stderr,
			domain.ErrorParam{Key: "name", Value: name},
		)
	}
	return domain.NewUnknownErrorWith(
		errcodes.GitError,
		stderr,
		domain.ErrorParam{Key: "error", Value: stderr},
	)
}

func extractNotFullyMergedBranchName(stderr string) string {
	lower := asciiLower(stderr)
	const marker = "' is not fully merged"
	end := strings.Index(lower, marker)
	if end < 0 {
		return ""
	}
	const branchPrefix = "branch '"
	start := strings.LastIndex(lower[:end], branchPrefix)
	if start < 0 {
		return ""
	}
	start += len(branchPrefix)
	if start > end {
		return ""
	}
	return stderr[start:end]
}

// asciiLower lowercases ASCII letters only so byte offsets stay aligned with s.
func asciiLower(s string) string {
	b := []byte(s)
	for i, c := range b {
		if c >= 'A' && c <= 'Z' {
			b[i] = c + ('a' - 'A')
		}
	}
	return string(b)
}
