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
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	gitDir, err := a.Git.GitDir(ctx, repo.Path)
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
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListBranches(ctx, repo.Path)
}

func (a *AppContext) CreateBranch(ctx context.Context, workspaceID, repoID, name, fromSHA string, force bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CreateBranch(ctx, repo.Path, name, fromSHA, force)
	})
}

func (a *AppContext) DeleteBranch(ctx context.Context, workspaceID, repoID, name string, force bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.recordMutation(ctx, repo.Path, "delete branch", "refs/heads/"+name, false, func(ctx context.Context) error {
		return a.Git.DeleteBranch(ctx, repo.Path, name, force)
	})
}

func (a *AppContext) CheckoutBranch(ctx context.Context, workspaceID, repoID, name string, force bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CheckoutBranch(ctx, repo.Path, name, force)
	})
}

func (a *AppContext) CheckoutRemoteBranch(ctx context.Context, workspaceID, repoID, remoteBranch string) (domain.CheckoutRemoteOutcome, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return domain.CheckoutRemoteOutcome{}, err
	}
	var out domain.CheckoutRemoteOutcome
	err = a.runWithWatcherSuppressed(func() error {
		var cErr error
		out, cErr = a.Git.CheckoutRemoteBranch(ctx, repo.Path, remoteBranch)
		return cErr
	})
	return out, err
}

func (a *AppContext) CheckoutCommit(ctx context.Context, workspaceID, repoID, oid string, force bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CheckoutCommit(ctx, repo.Path, oid, force)
	})
}

func (a *AppContext) RenameBranch(ctx context.Context, workspaceID, repoID, oldName, newName string, force bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.RenameBranch(ctx, repo.Path, oldName, newName, force)
	})
}

func (a *AppContext) SetBranchUpstream(ctx context.Context, workspaceID, repoID, branch string, upstream *string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.SetBranchUpstream(ctx, repo.Path, branch, upstream)
	})
}

func (a *AppContext) MergePreview(ctx context.Context, workspaceID, repoID, branch string) (gitcli.MergePreviewResult, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.MergePreviewResult{}, err
	}
	return a.Git.MergePreview(ctx, repo.Path, branch)
}

func (a *AppContext) MergeBranch(ctx context.Context, workspaceID, repoID, branch string, noFF bool) (gitcli.MergeResult, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.MergeResult{}, err
	}
	var res gitcli.MergeResult
	err = a.recordMutation(ctx, repo.Path, "merge", "", true, func(ctx context.Context) error {
		var mErr error
		res, mErr = a.Git.MergeBranch(ctx, repo.Path, branch, noFF)
		return mErr
	})
	return res, err
}

func (a *AppContext) ListConflicts(ctx context.Context, workspaceID, repoID string) ([]gitcli.ConflictFile, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListConflicts(ctx, repo.Path)
}

func (a *AppContext) GetConflictSides(ctx context.Context, workspaceID, repoID, relPath string) (gitcli.ConflictSides, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.ConflictSides{}, err
	}
	return a.Git.GetConflictSides(ctx, repo.Path, relPath)
}

// ReadWorktreeTextFile reads a relative path inside the repository worktree safely.
func (a *AppContext) ReadWorktreeTextFile(ctx context.Context, workspaceID, repoID, relPath string) (string, error) {
	if err := gitcli.RejectEscapingSyntax(relPath); err != nil {
		return "", err
	}
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	workdir, err := a.Git.Workdir(ctx, repo.Path)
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
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.ResolveConflict(ctx, repo.Path, relPath, content)
	})
}

func (a *AppContext) AbortMerge(ctx context.Context, workspaceID, repoID string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.AbortMerge(ctx, repo.Path)
	})
}

func (a *AppContext) RebaseBranch(ctx context.Context, workspaceID, repoID, upstream string) (bool, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repo.Path, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.RebaseBranch(ctx, repo.Path, upstream)
		return rErr
	})
	return paused, err
}

func (a *AppContext) PlanInteractiveRebase(ctx context.Context, workspaceID, repoID, base string) ([]gitcli.InteractiveRebaseTodo, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.PlanInteractiveRebase(ctx, repo.Path, base)
}

func (a *AppContext) PushedOIDsInTodos(ctx context.Context, workspaceID, repoID, base string, todos []gitcli.InteractiveRebaseTodo) ([]string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.PushedOIDsInTodos(ctx, repo.Path, base, todos)
}

func (a *AppContext) ExecuteInteractiveRebase(ctx context.Context, workspaceID, repoID, base string, todos []gitcli.InteractiveRebaseTodo) (bool, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repo.Path, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.ExecuteInteractiveRebase(ctx, repo.Path, base, todos, "")
		return rErr
	})
	return paused, err
}

func (a *AppContext) RebaseContinue(ctx context.Context, workspaceID, repoID string) (bool, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repo.Path, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.RebaseContinue(ctx, repo.Path)
		return rErr
	})
	return paused, err
}

func (a *AppContext) RebaseAbort(ctx context.Context, workspaceID, repoID string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.RebaseAbort(ctx, repo.Path)
	})
}

func (a *AppContext) RebaseSkip(ctx context.Context, workspaceID, repoID string) (bool, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return false, err
	}
	var paused bool
	err = a.recordMutation(ctx, repo.Path, "rebase", "", true, func(ctx context.Context) error {
		var rErr error
		paused, rErr = a.Git.RebaseSkip(ctx, repo.Path)
		return rErr
	})
	return paused, err
}

func (a *AppContext) RevertCommit(ctx context.Context, workspaceID, repoID, oid string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.recordMutation(ctx, repo.Path, "revert", "", true, func(ctx context.Context) error {
		return a.Git.RevertCommit(ctx, repo.Path, oid)
	})
}

func (a *AppContext) CherryPickCommit(ctx context.Context, workspaceID, repoID, oid string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.recordMutation(ctx, repo.Path, "cherry-pick", "", true, func(ctx context.Context) error {
		return a.Git.CherryPickCommit(ctx, repo.Path, oid)
	})
}

// ResetCommit resets the checked-out branch to oid using mode ("soft", "mixed", or "hard").
func (a *AppContext) ResetCommit(ctx context.Context, workspaceID, repoID, oid, mode string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	mode = strings.ToLower(strings.TrimSpace(mode))
	if mode == "" {
		mode = "hard"
	}
	return a.recordMutation(ctx, repo.Path, "reset "+mode, "", mode == "hard", func(ctx context.Context) error {
		return a.Git.Reset(ctx, repo.Path, oid, mode)
	})
}

func (a *AppContext) ResetHard(ctx context.Context, workspaceID, repoID, oid string) error {
	return a.ResetCommit(ctx, workspaceID, repoID, oid, "hard")
}

func (a *AppContext) ListStashes(ctx context.Context, workspaceID, repoID string) ([]domain.StashEntry, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListStashes(ctx, repo.Path)
}

func (a *AppContext) SaveStash(ctx context.Context, workspaceID, repoID, message string, includeUntracked bool) (string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var oid string
	err = a.runWithWatcherSuppressed(func() error {
		var sErr error
		oid, sErr = a.Git.SaveStash(ctx, repo.Path, message, includeUntracked)
		return sErr
	})
	return oid, err
}

func (a *AppContext) ApplyStashAction(ctx context.Context, workspaceID, repoID string, index uint32, action domain.StashAction) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		switch action {
		case domain.StashActionApply:
			return a.Git.ApplyStash(ctx, repo.Path, index)
		case domain.StashActionPop:
			return a.Git.PopStash(ctx, repo.Path, index)
		case domain.StashActionDrop:
			return a.Git.DropStash(ctx, repo.Path, index)
		default:
			return nil
		}
	})
}

func (a *AppContext) StashDiff(ctx context.Context, workspaceID, repoID, oid string) (gitcli.DiffSummary, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffSummary{}, err
	}
	return a.Git.StashDiff(ctx, repo.Path, oid)
}

func (a *AppContext) ListTags(ctx context.Context, workspaceID, repoID string) ([]gitcli.TagInfo, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListTags(ctx, repo.Path)
}

func (a *AppContext) CreateTag(ctx context.Context, workspaceID, repoID, name, target, message string, annotated bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.CreateTag(ctx, repo.Path, name, target, message, annotated)
	})
}

func (a *AppContext) DeleteTag(ctx context.Context, workspaceID, repoID, name string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DeleteTag(ctx, repo.Path, name)
	})
}
