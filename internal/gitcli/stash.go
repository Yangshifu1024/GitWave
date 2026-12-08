package gitcli

import (
	"bytes"
	"context"
	"fmt"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/oscommands"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
)

// ListStashes returns all stash entries ordered from newest (index 0) to oldest.
func (c *GitClient) ListStashes(ctx context.Context, repoPath string) ([]domain.StashEntry, error) {
	res, err := c.RunRead(ctx, repoPath, "stash", "list", "--format=%gd%x1f%H%x1f%s%x1e")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("stash", res, err)
	}

	entries := []domain.StashEntry{}
	for _, rec := range bytes.Split(res.Stdout, []byte{0x1e}) {
		rec = bytes.TrimLeft(rec, "\r\n")
		if len(rec) == 0 {
			continue
		}
		fields := strings.Split(string(rec), "\x1f")
		if len(fields) < 3 {
			continue
		}
		idx := parseStashIndex(fields[0], uint32(len(entries)))
		entries = append(entries, domain.StashEntry{
			Index:   idx,
			OID:     strings.TrimSpace(fields[1]),
			Message: strings.TrimSpace(fields[2]),
		})
	}
	return entries, nil
}

func parseStashIndex(reflogSelector string, fallback uint32) uint32 {
	// Format: "stash@{0}"
	start := strings.IndexByte(reflogSelector, '{')
	end := strings.IndexByte(reflogSelector, '}')
	if start >= 0 && end > start+1 {
		if n, err := strconv.ParseUint(reflogSelector[start+1:end], 10, 32); err == nil {
			return uint32(n)
		}
	}
	return fallback
}

// SaveStash creates a stash entry and returns its commit OID (empty string if nothing to stash).
func (c *GitClient) SaveStash(ctx context.Context, repoPath, message string, includeUntracked bool) (string, error) {
	args := []string{"stash", "push"}
	if includeUntracked {
		args = append(args, "-u")
	}
	if strings.TrimSpace(message) != "" {
		args = append(args, "-m", message)
	}
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("stash", res, err)
	}
	if strings.Contains(string(res.Stdout), "No local changes to save") {
		return "", nil
	}
	oidRes, oidErr := c.RunRead(ctx, repoPath, "rev-parse", "--verify", "stash@{0}")
	if oidErr != nil || oidRes.ExitCode != 0 {
		return "", nil
	}
	return strings.TrimSpace(string(oidRes.Stdout)), nil
}

// ApplyStash applies `stash@{index}` without dropping it.
func (c *GitClient) ApplyStash(ctx context.Context, repoPath string, index uint32) error {
	ref := fmt.Sprintf("stash@{%d}", index)
	res, err := c.RunWrite(ctx, repoPath, "stash", "apply", ref)
	if err != nil || res.ExitCode != 0 {
		return classifyStashApplyErr(res, err)
	}
	return nil
}

// PopStash applies `stash@{index}` and removes it on clean apply.
func (c *GitClient) PopStash(ctx context.Context, repoPath string, index uint32) error {
	ref := fmt.Sprintf("stash@{%d}", index)
	res, err := c.RunWrite(ctx, repoPath, "stash", "pop", ref)
	if err != nil || res.ExitCode != 0 {
		return classifyStashApplyErr(res, err)
	}
	return nil
}

// DropStash drops `stash@{index}`.
func (c *GitClient) DropStash(ctx context.Context, repoPath string, index uint32) error {
	ref := fmt.Sprintf("stash@{%d}", index)
	res, err := c.RunWrite(ctx, repoPath, "stash", "drop", ref)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("stash", res, err)
	}
	return nil
}

// StashDiff returns the diff summary for a stash commit, including untracked files (^3) when present.
func (c *GitClient) StashDiff(ctx context.Context, repoPath, oid string) (DiffSummary, error) {
	res, err := c.RunRead(ctx, repoPath, "stash", "show", "-p", "--no-ext-diff", "--no-color", oid)
	if err != nil || res.ExitCode != 0 {
		return DiffSummary{}, ClassifyGitError("stash", res, err)
	}
	files, err := patch.ParseUnifiedDiff(res.Stdout)
	if err != nil {
		return DiffSummary{}, err
	}
	summary := NewDiffSummary(files)

	// Check 3rd parent (^3) created by `git stash -u` for untracked files.
	unRes, unErr := c.RunRead(ctx, repoPath, "ls-tree", "--name-only", "-r", "-z", oid+"^3")
	if unErr == nil && unRes.ExitCode == 0 {
		var extraFiles []domain.FileDiff
		for _, rec := range bytes.Split(unRes.Stdout, []byte{0}) {
			if len(rec) == 0 {
				continue
			}
			p := string(rec)
			blob, found, rErr := c.ReadFileAt(ctx, repoPath, oid+"^3", p, 2*1024*1024)
			if rErr == nil && found {
				fd := synthesizeAddedBlobDiff(p, blob)
				t := true
				fd.Untracked = &t
				extraFiles = append(extraFiles, fd)
			}
		}
		if len(extraFiles) > 0 {
			summary = summary.MergeDedupByPath(NewDiffSummary(extraFiles))
		}
	}
	return summary, nil
}

func classifyStashApplyErr(res oscommands.Result, err error) error {
	if err != nil {
		return ClassifyGitError("stash", res, err)
	}
	combined := strings.ToLower(string(res.Stdout) + "\n" + string(res.Stderr))
	if strings.Contains(combined, "conflict") {
		return domain.NewProtocolError(
			errcodes.GitStashApplyConflicts,
			"Applying the stash left conflicts. The stash was kept.",
		)
	}
	if strings.Contains(combined, "already exists, no checkout") || strings.Contains(combined, "untracked working tree files") {
		return domain.NewProtocolError(
			errcodes.GitStashUntrackedCollision,
			"Untracked files in the stash conflict with tracked paths. The stash was kept.",
		)
	}
	return ClassifyGitError("stash", res, nil)
}
