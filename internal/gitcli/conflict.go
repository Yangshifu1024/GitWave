package gitcli

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// ConflictFile identifies one unmerged path in the index.
type ConflictFile struct {
	Path           string `json:"path"`
	IsDeleteModify bool   `json:"is_delete_modify"`
}

// ConflictSides holds the decoded text sides (:1: base, :2: ours, :3: theirs) for a conflicted file.
type ConflictSides struct {
	Path   string  `json:"path"`
	Base   *string `json:"base"`
	Ours   *string `json:"ours"`
	Theirs *string `json:"theirs"`
}

// ListConflicts returns all unmerged index paths and flags delete/modify tree conflicts.
func (c *GitClient) ListConflicts(ctx context.Context, repoPath string) ([]ConflictFile, error) {
	res, err := c.RunRead(ctx, repoPath, "ls-files", "-u", "-z")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("ls-files", res, err)
	}

	type stages struct {
		has1, has2, has3 bool
	}
	byPath := make(map[string]*stages)
	for _, rec := range bytes.Split(res.Stdout, []byte{0}) {
		if len(rec) == 0 {
			continue
		}
		// Format: "<mode> <oid> <stage>\t<path>"
		meta, path, ok := strings.Cut(string(rec), "\t")
		if !ok || path == "" {
			continue
		}
		fields := strings.Fields(meta)
		if len(fields) < 3 {
			continue
		}
		st, exists := byPath[path]
		if !exists {
			st = &stages{}
			byPath[path] = st
		}
		switch fields[2] {
		case "1":
			st.has1 = true
		case "2":
			st.has2 = true
		case "3":
			st.has3 = true
		}
	}

	paths := make([]string, 0, len(byPath))
	for p := range byPath {
		paths = append(paths, p)
	}
	sort.Strings(paths)

	out := make([]ConflictFile, 0, len(paths))
	for _, p := range paths {
		st := byPath[p]
		out = append(out, ConflictFile{
			Path:           p,
			IsDeleteModify: !st.has2 || !st.has3,
		})
	}
	return out, nil
}

// GetConflictSides reads :1: (base), :2: (ours), and :3: (theirs) from the index without temp files.
func (c *GitClient) GetConflictSides(ctx context.Context, repoPath, relPath string) (ConflictSides, error) {
	if err := RejectEscapingSyntax(relPath); err != nil {
		return ConflictSides{}, err
	}
	const maxConflictSideBytes = 8 * 1024 * 1024
	sides := ConflictSides{Path: relPath}

	if b, found, err := c.ReadFileAt(ctx, repoPath, ":1", relPath, maxConflictSideBytes); err != nil {
		return ConflictSides{}, err
	} else if found {
		s := string(b)
		sides.Base = &s
	}

	if b, found, err := c.ReadFileAt(ctx, repoPath, ":2", relPath, maxConflictSideBytes); err != nil {
		return ConflictSides{}, err
	} else if found {
		s := string(b)
		sides.Ours = &s
	}

	if b, found, err := c.ReadFileAt(ctx, repoPath, ":3", relPath, maxConflictSideBytes); err != nil {
		return ConflictSides{}, err
	} else if found {
		s := string(b)
		sides.Theirs = &s
	}

	return sides, nil
}

// ResolveConflict writes resolved content into the worktree and stages the file.
func (c *GitClient) ResolveConflict(ctx context.Context, repoPath, relPath, content string) error {
	workdir, err := c.Workdir(ctx, repoPath)
	if err != nil {
		return err
	}
	if err := EnsurePathInWorkdir(workdir, relPath); err != nil {
		return err
	}
	abs := filepath.Join(workdir, filepath.FromSlash(relPath))
	if err := os.MkdirAll(filepath.Dir(abs), 0o755); err != nil {
		return domain.NewUnknownErrorWith(
			errcodes.GitFSError,
			fmt.Sprintf("fs: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	if err := os.WriteFile(abs, []byte(content), 0o644); err != nil {
		return domain.NewUnknownErrorWith(
			errcodes.GitFSError,
			fmt.Sprintf("fs: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return c.StagePaths(ctx, repoPath, []string{relPath})
}

// KeepConflictDeletion removes an unmerged entry from the index only while
// the worktree path is absent. A file restored since the read is preserved.
func (c *GitClient) KeepConflictDeletion(ctx context.Context, repoPath, relPath string) error {
	workdir, err := c.Workdir(ctx, repoPath)
	if err != nil {
		return err
	}
	if err := EnsurePathInWorkdir(workdir, relPath); err != nil {
		return err
	}
	pathspec := literalPathspec(relPath)
	check := func() error {
		if _, statErr := os.Lstat(filepath.Join(workdir, filepath.FromSlash(relPath))); !os.IsNotExist(statErr) {
			return fmt.Errorf("cannot stage deletion: %s is no longer missing or cannot be inspected", relPath)
		}
		current, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "ls-files", "--unmerged", "-z", "--", pathspec))
		if err != nil || current.ExitCode != 0 {
			return ClassifyGitError("ls-files", current, err)
		}
		if len(current.Stdout) == 0 {
			return fmt.Errorf("conflict already resolved: %s", relPath)
		}
		return nil
	}
	res, err := c.runCheckedWrite(ctx, repoPath, nil, check, "rm", "--cached", "-f", "--", pathspec)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("rm", res, err)
	}
	return nil
}

// AbortMerge aborts an in-progress merge (`git merge --abort`).
func (c *GitClient) AbortMerge(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "merge", "--abort")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("merge", res, err)
	}
	return nil
}

// IsMergeInProgress reports whether `<git-dir>/MERGE_HEAD` exists.
func (c *GitClient) IsMergeInProgress(ctx context.Context, repoPath string) bool {
	return c.isMergeHeadPresent(ctx, repoPath)
}
