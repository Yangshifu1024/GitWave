package app

import (
	"context"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

// RepoOpState classifies an ongoing multi-step Git state (merge, rebase, revert, cherry-pick).
type RepoOpState string

const (
	RepoStateClean         RepoOpState = "clean"
	RepoStateMerging       RepoOpState = "merging"
	RepoStateRebasing      RepoOpState = "rebasing"
	RepoStateReverting     RepoOpState = "reverting"
	RepoStateCherryPicking RepoOpState = "cherry_picking"
)

// DetectRepoState inspects Git state markers (`MERGE_HEAD`, `rebase-merge`, etc.) in repoID.
func (a *AppContext) DetectRepoState(ctx context.Context, workspaceID, repoID string) (RepoOpState, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	gitDir, err := a.Git.GitDir(ctx, repoPath)
	if err != nil {
		return "", err
	}
	exists := func(name string) bool {
		_, sErr := os.Stat(filepath.Join(gitDir, name))
		return sErr == nil
	}
	switch {
	case exists("rebase-merge") || exists("rebase-apply"):
		return RepoStateRebasing, nil
	case exists("MERGE_HEAD"):
		return RepoStateMerging, nil
	case exists("REVERT_HEAD"):
		return RepoStateReverting, nil
	case exists("CHERRY_PICK_HEAD"):
		return RepoStateCherryPicking, nil
	default:
		return RepoStateClean, nil
	}
}

func (a *AppContext) ListBranches(ctx context.Context, workspaceID, repoID string) ([]domain.BranchInfo, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListBranches(ctx, repoPath)
}

func (a *AppContext) CreateBranch(ctx context.Context, workspaceID, repoID, name, fromSHA string, force bool) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CreateBranch(ctx, repoPath, name, fromSHA, force)
	})
}

func (a *AppContext) DeleteBranch(ctx context.Context, workspaceID, repoID, name string, force bool) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.recordMutation(ctx, repoPath, "delete branch", "refs/heads/"+name, false, func(ctx context.Context) error {
		return a.Git.DeleteBranch(ctx, repoPath, name, force)
	})
}

func (a *AppContext) CheckoutBranch(ctx context.Context, workspaceID, repoID, name string, force bool) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CheckoutBranch(ctx, repoPath, name, force)
	})
}

func (a *AppContext) CheckoutRemoteBranch(ctx context.Context, workspaceID, repoID, remoteBranch string) (domain.CheckoutRemoteOutcome, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return domain.CheckoutRemoteOutcome{}, err
	}
	var out domain.CheckoutRemoteOutcome
	err = a.runWithWatcherSuppressed(func() error {
		var cErr error
		out, cErr = a.Git.CheckoutRemoteBranch(ctx, repoPath, remoteBranch)
		return cErr
	})
	return out, err
}

func (a *AppContext) CheckoutCommit(ctx context.Context, workspaceID, repoID, oid string, force bool) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CheckoutCommit(ctx, repoPath, oid, force)
	})
}

func (a *AppContext) RenameBranch(ctx context.Context, workspaceID, repoID, oldName, newName string, force bool) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.RenameBranch(ctx, repoPath, oldName, newName, force)
	})
}

func (a *AppContext) SetBranchUpstream(ctx context.Context, workspaceID, repoID, branch string, upstream *string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.SetBranchUpstream(ctx, repoPath, branch, upstream)
	})
}

func (a *AppContext) MergePreview(ctx context.Context, workspaceID, repoID, branch string) (gitcli.MergePreviewResult, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.MergePreviewResult{}, err
	}
	return a.Git.MergePreview(ctx, repoPath, branch)
}

func (a *AppContext) MergeBranch(ctx context.Context, workspaceID, repoID, branch string, noFF bool) (gitcli.MergeResult, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.MergeResult{}, err
	}
	var res gitcli.MergeResult
	err = a.recordMutation(ctx, repoPath, "merge", "", true, func(ctx context.Context) error {
		var mErr error
		res, mErr = a.Git.MergeBranch(ctx, repoPath, branch, noFF)
		return mErr
	})
	return res, err
}

func (a *AppContext) ListConflicts(ctx context.Context, workspaceID, repoID string) ([]gitcli.ConflictFile, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListConflicts(ctx, repoPath)
}

func (a *AppContext) GetConflictSides(ctx context.Context, workspaceID, repoID, relPath string) (gitcli.ConflictSides, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.ConflictSides{}, err
	}
	return a.Git.GetConflictSides(ctx, repoPath, relPath)
}

// ReadWorktreeTextFile reads a relative path inside the repository worktree safely.
func (a *AppContext) ReadWorktreeTextFile(ctx context.Context, workspaceID, repoID, relPath string) (string, error) {
	if err := gitcli.RejectEscapingSyntax(relPath); err != nil {
		return "", err
	}
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	workdir, err := a.Git.Workdir(ctx, repoPath)
	if err != nil {
		return "", err
	}
	cleanRoot := filepath.Clean(workdir)
	absTarget := filepath.Clean(filepath.Join(cleanRoot, filepath.FromSlash(relPath)))
	if absTarget != cleanRoot && !strings.HasPrefix(absTarget, cleanRoot+string(filepath.Separator)) {
		return "", domain.NewProtocolError(errcodes.GitPathEscapesWorktree, "path escapes repository worktree")
	}
	raw, readErr := os.ReadFile(absTarget)
	if readErr != nil {
		return "", domain.NewUnknownError(errcodes.GitError, readErr.Error()).WithCause(readErr)
	}
	return string(raw), nil
}

func (a *AppContext) ResolveConflict(ctx context.Context, workspaceID, repoID, relPath, content string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.ResolveConflict(ctx, repoPath, relPath, content)
	})
}

func (a *AppContext) KeepConflictDeletion(ctx context.Context, workspaceID, repoID, relPath string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error { return a.Git.KeepConflictDeletion(ctx, repoPath, relPath) })
}

func (a *AppContext) AbortMerge(ctx context.Context, workspaceID, repoID string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.AbortMerge(ctx, repoPath)
	})
}

func (a *AppContext) RebaseBranch(ctx context.Context, workspaceID, repoID, upstream string) (bool, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repoPath, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.RebaseBranch(ctx, repoPath, upstream)
		return rErr
	})
	return paused, err
}

func (a *AppContext) PlanInteractiveRebase(ctx context.Context, workspaceID, repoID, base string) ([]gitcli.InteractiveRebaseTodo, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.PlanInteractiveRebase(ctx, repoPath, base)
}

func (a *AppContext) PushedOIDsInTodos(ctx context.Context, workspaceID, repoID, base string, todos []gitcli.InteractiveRebaseTodo) ([]string, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.PushedOIDsInTodos(ctx, repoPath, base, todos)
}

func (a *AppContext) ExecuteInteractiveRebase(ctx context.Context, workspaceID, repoID, base string, todos []gitcli.InteractiveRebaseTodo) (bool, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repoPath, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.ExecuteInteractiveRebase(ctx, repoPath, base, todos, "")
		return rErr
	})
	return paused, err
}

func (a *AppContext) RebaseContinue(ctx context.Context, workspaceID, repoID string) (bool, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repoPath, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.RebaseContinue(ctx, repoPath)
		return rErr
	})
	return paused, err
}

func (a *AppContext) RebaseAbort(ctx context.Context, workspaceID, repoID string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.RebaseAbort(ctx, repoPath)
	})
}

func (a *AppContext) RebaseSkip(ctx context.Context, workspaceID, repoID string) (bool, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repoPath, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.RebaseSkip(ctx, repoPath)
		return rErr
	})
	return paused, err
}

func (a *AppContext) RevertCommit(ctx context.Context, workspaceID, repoID, oid string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.recordMutation(ctx, repoPath, "revert", "", true, func(ctx context.Context) error {
		return a.Git.RevertCommit(ctx, repoPath, oid)
	})
}

func (a *AppContext) CherryPickCommit(ctx context.Context, workspaceID, repoID, oid string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.recordMutation(ctx, repoPath, "cherry-pick", "", true, func(ctx context.Context) error {
		return a.Git.CherryPickCommit(ctx, repoPath, oid)
	})
}

// ResetCommit resets the checked-out branch to oid using mode ("soft", "mixed", or "hard").
func (a *AppContext) ResetCommit(ctx context.Context, workspaceID, repoID, oid, mode string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	mode = strings.ToLower(strings.TrimSpace(mode))
	if mode == "" {
		mode = "hard"
	}
	return a.recordMutation(ctx, repoPath, "reset "+mode, "", mode == "hard", func(ctx context.Context) error {
		return a.Git.Reset(ctx, repoPath, oid, mode)
	})
}

func (a *AppContext) ResetHard(ctx context.Context, workspaceID, repoID, oid string) error {
	return a.ResetCommit(ctx, workspaceID, repoID, oid, "hard")
}

func (a *AppContext) ListStashes(ctx context.Context, workspaceID, repoID string) ([]domain.StashEntry, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListStashes(ctx, repoPath)
}

func (a *AppContext) SaveStash(ctx context.Context, workspaceID, repoID, message string, includeUntracked bool) (string, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var oid string
	err = a.runWithWatcherSuppressed(func() error {
		var sErr error
		oid, sErr = a.Git.SaveStash(ctx, repoPath, message, includeUntracked)
		return sErr
	})
	return oid, err
}

func (a *AppContext) ApplyStashAction(ctx context.Context, workspaceID, repoID string, index uint32, action domain.StashAction) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		switch action {
		case domain.StashActionApply:
			return a.Git.ApplyStash(ctx, repoPath, index)
		case domain.StashActionPop:
			return a.Git.PopStash(ctx, repoPath, index)
		case domain.StashActionDrop:
			return a.Git.DropStash(ctx, repoPath, index)
		default:
			return nil
		}
	})
}

func (a *AppContext) StashDiff(ctx context.Context, workspaceID, repoID, oid string) (gitcli.DiffSummary, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffSummary{}, err
	}
	return a.Git.StashDiff(ctx, repoPath, oid)
}

func (a *AppContext) ListTags(ctx context.Context, workspaceID, repoID string) ([]gitcli.TagInfo, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListTags(ctx, repoPath)
}

func (a *AppContext) CreateTag(ctx context.Context, workspaceID, repoID, name, target, message string, annotated bool) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CreateTag(ctx, repoPath, name, target, message, annotated)
	})
}

func (a *AppContext) DeleteTag(ctx context.Context, workspaceID, repoID, name string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DeleteTag(ctx, repoPath, name)
	})
}
