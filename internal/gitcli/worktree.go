package gitcli

import (
	"bytes"
	"context"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// ListWorktrees lists all worktrees associated with the repository.
func (c *GitClient) ListWorktrees(ctx context.Context, repoPath string) ([]domain.WorktreeInfo, error) {
	res, err := c.RunRead(ctx, repoPath, "worktree", "list", "--porcelain", "-z")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("worktree", res, err)
	}

	var list []domain.WorktreeInfo
	stanzas := bytes.Split(res.Stdout, []byte{0, 0})
	for idx, stanza := range stanzas {
		if len(bytes.Trim(stanza, "\x00\r\n")) == 0 {
			continue
		}
		var (
			wtPath string
			branch *string
			locked bool
		)
		for _, rawLine := range bytes.Split(stanza, []byte{0}) {
			line := string(rawLine)
			switch {
			case strings.HasPrefix(line, "worktree "):
				wtPath = strings.TrimPrefix(line, "worktree ")
			case strings.HasPrefix(line, "branch "):
				ref := strings.TrimPrefix(line, "branch ")
				short := strings.TrimPrefix(ref, "refs/heads/")
				branch = &short
			case line == "locked" || strings.HasPrefix(line, "locked "):
				locked = true
			}
		}
		if wtPath == "" {
			continue
		}
		list = append(list, domain.WorktreeInfo{
			Name:     filepath.Base(wtPath),
			Path:     wtPath,
			IsMain:   idx == 0,
			IsLocked: locked,
			Branch:   branch,
		})
	}
	if list == nil {
		return []domain.WorktreeInfo{}, nil
	}
	return list, nil
}

// AddWorktree creates a new linked worktree at wtPath.
func (c *GitClient) AddWorktree(ctx context.Context, repoPath, wtPath, branch string, createBranch bool) error {
	trimmedPath := strings.TrimSpace(wtPath)
	if trimmedPath == "" {
		return domain.NewProtocolError(errcodes.GitWorktreePathRequired, "enter a local path with a directory name")
	}
	args := []string{"worktree", "add"}
	if createBranch && strings.TrimSpace(branch) != "" {
		args = append(args, "-b", strings.TrimSpace(branch), trimmedPath)
	} else {
		args = append(args, trimmedPath)
		if strings.TrimSpace(branch) != "" {
			args = append(args, strings.TrimSpace(branch))
		}
	}
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("worktree", res, err)
	}
	return nil
}

// RemoveWorktree removes a linked worktree (refusing the main worktree).
func (c *GitClient) RemoveWorktree(ctx context.Context, repoPath, nameOrPath string, force bool) error {
	wts, err := c.ListWorktrees(ctx, repoPath)
	if err != nil {
		return err
	}
	target := nameOrPath
	for _, wt := range wts {
		if wt.Name == nameOrPath || wt.Path == nameOrPath || filepath.Clean(wt.Path) == filepath.Clean(nameOrPath) {
			if wt.IsMain {
				return domain.NewProtocolError(errcodes.GitWorktreeRemoveMain, "the main worktree cannot be removed")
			}
			target = wt.Path
			break
		}
	}

	args := []string{"worktree", "remove"}
	if force {
		args = append(args, "--force")
	}
	args = append(args, target)
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("worktree", res, err)
	}
	return nil
}
