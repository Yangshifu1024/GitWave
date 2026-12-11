package gitcli

import (
	"context"
	"errors"
	"fmt"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
	"github.com/google/uuid"
	"os"
	"path/filepath"
	"strings"
)

// LocalBranch returns the full checked-out ref. A detached HEAD has no branch.
func (c *GitClient) LocalBranch(ctx context.Context, path string) (string, error) {
	result, err := c.RunRead(ctx, path, "symbolic-ref", "-q", "HEAD")
	if err == nil && result.ExitCode == 1 {
		return "", nil
	}
	if err != nil || result.ExitCode != 0 {
		return "", ClassifyGitError("symbolic-ref", result, err)
	}
	return strings.TrimSpace(string(result.Stdout)), nil
}

// LocalBranchOID returns an empty OID for a deleted or unborn branch.
func (c *GitClient) LocalBranchOID(ctx context.Context, path, ref string) (string, error) {
	if !strings.HasPrefix(ref, "refs/heads/") {
		return "", fmt.Errorf("invalid local branch %q", ref)
	}
	result, err := c.RunRead(ctx, path, "rev-parse", "--verify", "--quiet", ref)
	if err == nil && result.ExitCode == 1 {
		return "", nil
	}
	if err != nil || result.ExitCode != 0 {
		return "", ClassifyGitError("rev-parse", result, err)
	}
	return strings.TrimSpace(string(result.Stdout)), nil
}

func (c *GitClient) UndoPublished(ctx context.Context, path, from, to string) (bool, error) {
	if from == "" {
		return false, nil
	}
	args := []string{"for-each-ref", "--count=1", "--format=%(refname)", "--contains=" + from, "refs/remotes/"}
	result, err := c.RunRead(ctx, path, args...)
	if err != nil || result.ExitCode != 0 {
		return false, ClassifyGitError("for-each-ref", result, err)
	}
	if len(result.Stdout) == 0 {
		return false, nil
	}
	if to != "" {
		result, err = c.RunRead(ctx, path, "merge-base", "--is-ancestor", from, to)
		if err != nil || result.ExitCode > 1 {
			return false, ClassifyGitError("merge-base", result, err)
		}
		return result.ExitCode == 1, nil
	}
	return true, nil
}

// MoveForUndo moves a local branch using an expected-old-value ref transaction.
// A two-tree checkout protects new local edits made after the confirmation.
func (c *GitClient) MoveForUndo(ctx context.Context, path, ref, from, to, op string, checkout, branchOnly bool) error {
	if !strings.HasPrefix(ref, "refs/heads/") || from == to {
		return fmt.Errorf("invalid undo target")
	}
	gitDir, err := c.GitDir(ctx, path)
	if err != nil {
		return err
	}
	key := c.lockKey(ctx, path)
	return c.locker.WithWriteLock(ctx, key, func() error {
		run := func(ctx context.Context, args ...string) (string, error) {
			result, err := c.runner.Run(ctx, c.builder.Build(path, false, false, args...))
			if err != nil || result.ExitCode != 0 {
				return "", ClassifyGitError(args[0], result, err)
			}
			return strings.TrimSpace(string(result.Stdout)), nil
		}
		if err := checkUndoState(gitDir); err != nil {
			return err
		}
		if branchOnly {
			// Also guard redo of branch deletion in a linked worktree.
			worktrees, err := run(ctx, "worktree", "list", "--porcelain", "-z")
			if err != nil {
				return err
			}
			for _, line := range strings.Split(worktrees, "\x00") {
				if line == "branch "+ref {
					return fmt.Errorf("branch is checked out in a worktree")
				}
			}
		} else {
			head, err := run(ctx, "symbolic-ref", "-q", "HEAD")
			if err != nil {
				return err
			}
			if head != ref {
				return fmt.Errorf("check out %s before undo", ref)
			}
		}
		if checkout {
			status, err := run(ctx, "status", "--porcelain", "-z", "--untracked-files=normal")
			if err != nil {
				return err
			}
			if status != "" {
				return fmt.Errorf("commit or set aside local changes before undo")
			}
		}
		update := func(ctx context.Context, old, newOID, message string) error {
			if old == "" {
				old = strings.Repeat("0", len(newOID))
			}
			args := []string{"update-ref", "--no-deref", "--create-reflog", "-m", message}
			if newOID == "" {
				args = append(args, "-d", ref, old)
			} else {
				args = append(args, ref, newOID, old)
			}
			_, err := run(ctx, args...)
			return err
		}
		if err := update(ctx, from, to, "gitwave: undo "+op); err != nil {
			return err
		}
		if checkout {
			finish := context.WithoutCancel(ctx)
			if _, err := run(finish, "read-tree", "-u", "-m", from, to); err != nil {
				if rollbackErr := update(finish, to, from, "gitwave: roll back incomplete undo"); rollbackErr != nil {
					return errors.Join(err, rollbackErr)
				}
				return errors.Join(err, c.restoreInterruptedCheckout(finish, path, from, to))
			}
		}
		return nil
	})
}

// CheckUndoState prevents offering undo during a paused sequence or merge.
func (c *GitClient) CheckUndoState(ctx context.Context, path string) error {
	dir, err := c.GitDir(ctx, path)
	if err != nil {
		return err
	}
	return checkUndoState(dir)
}

func checkUndoState(dir string) error {
	for _, marker := range []string{"MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply", "sequencer"} {
		_, err := os.Stat(filepath.Join(dir, marker))
		if err == nil {
			return fmt.Errorf("finish or abort the active Git operation before undo")
		}
		if !errors.Is(err, os.ErrNotExist) {
			return err
		}
	}
	return nil
}

type undoActionKey struct{}

type undoAction struct {
	message    string
	deletedOID string
}

func WithUndoAction(ctx context.Context, op string) context.Context {
	return context.WithValue(ctx, undoActionKey{}, &undoAction{message: "gitwave " + op + " " + uuid.NewString()})
}
func applyUndoAction(ctx context.Context, spec *oscommands.CmdSpec) {
	if ctx == nil {
		return
	}
	if action, ok := ctx.Value(undoActionKey{}).(*undoAction); ok {
		// Record the tagged move even when the repository did not previously
		// retain reflogs. This command-local setting leaves git config intact.
		spec.Args = append([]string{"-c", "core.logAllRefUpdates=true"}, spec.Args...)
		spec.Env = oscommands.MergeEnv(spec.Env, "GIT_REFLOG_ACTION="+action.message)
	}
}

// SingleRefMove verifies the operation's tagged reflog entry and its predecessor.
// An external ref move during capture must never be included in our journal.
func (c *GitClient) SingleRefMove(ctx context.Context, path, ref, before, after string) (bool, error) {
	action, _ := ctx.Value(undoActionKey{}).(*undoAction)
	if action == nil {
		return false, nil
	}
	if after == "" { // Git deletes this reflog; verify the full OID reported by git branch.
		return before != "" && action.deletedOID == before, nil
	}
	result, err := c.RunRead(ctx, path, "reflog", "show", "--format=%H%x09%gs", "-2", ref)
	if err != nil || result.ExitCode != 0 {
		return false, ClassifyGitError("reflog", result, err)
	}
	lines := strings.Split(strings.TrimSpace(string(result.Stdout)), "\n")
	oid, subject, ok := strings.Cut(lines[0], "\t")
	if !ok || oid != after || !strings.HasPrefix(subject, action.message) {
		return false, nil
	}
	if len(lines) == 1 {
		if before == "" {
			return true, nil
		}
		// The first reflog entry can have a nonzero old OID when logging
		// was previously disabled. Git exposes that old OID via @{1}.
		old, err := c.RunRead(ctx, path, "rev-parse", "--verify", "--quiet", ref+"@{1}")
		if err != nil {
			return false, err
		}
		return old.ExitCode == 0 && strings.TrimSpace(string(old.Stdout)) == before, nil
	}
	old, _, ok := strings.Cut(lines[1], "\t")
	return ok && old == before, nil
}
