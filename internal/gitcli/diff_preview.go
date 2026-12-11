package gitcli

import (
	"bytes"
	"context"
	"os"
	"path/filepath"
	"time"
	"unicode/utf8"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
)

// PreviewOptions controls DiffPreview scoping and bounding.
type PreviewOptions struct {
	Path      *string
	Staged    *bool
	CommitOID *string
	StashOID  *string
	Expanded  bool
}

// DiffPreview holds bounded diff results for working copy, commits, or stashes.
type DiffPreview struct {
	DiscardToken            string      `json:"-"`
	Diff                    DiffSummary `json:"diff"`
	Truncated               bool        `json:"truncated"`
	TooLarge                bool        `json:"too_large"`
	SelectedLineCounts      *[2]uint32  `json:"-"`
	SelectedWorktreeDeleted bool        `json:"-"`
	SelectedWorktreeModTime time.Time   `json:"-"`
	SelectedWorktreeSize    int64       `json:"-"`
}

func previewByteLimit(expanded bool) int64 {
	if expanded {
		return 8 * 1024 * 1024
	}
	return 2 * 1024 * 1024
}

func previewLineLimit(expanded bool) int {
	if expanded {
		return 50_000
	}
	return 5_000
}

func previewCharLimit(expanded bool) int {
	if expanded {
		return 200_000
	}
	return 50_000
}

// Preview builds a bounded DiffPreview. When opts.Path == nil, metadata-only FileDiffs (empty hunks) are returned.
func (c *GitClient) Preview(ctx context.Context, repoPath string, opts PreviewOptions) (DiffPreview, error) {
	if opts.Path != nil {
		if err := RejectEscapingSyntax(*opts.Path); err != nil {
			return DiffPreview{}, err
		}
	}

	targetOID := opts.CommitOID
	if opts.StashOID != nil {
		targetOID = opts.StashOID
	}
	if targetOID != nil {
		return c.previewObject(ctx, repoPath, *targetOID, opts.StashOID != nil, opts.Path, opts.Expanded)
	}

	res := DiffPreview{Diff: NewDiffSummary(nil)}
	if opts.Staged == nil || *opts.Staged {
		stagedPreview, err := c.previewWorkingSide(ctx, repoPath, true, opts.Path, opts.Expanded)
		if err != nil {
			return DiffPreview{}, err
		}
		res = stagedPreview
	}
	if opts.Staged == nil || !*opts.Staged {
		unstagedPreview, err := c.previewWorkingSide(ctx, repoPath, false, opts.Path, opts.Expanded)
		if err != nil {
			return DiffPreview{}, err
		}
		if len(res.Diff.Files) == 0 {
			res.SelectedLineCounts = unstagedPreview.SelectedLineCounts
		} else if len(unstagedPreview.Diff.Files) > 0 {
			res.SelectedLineCounts = nil
		}
		res.Diff = res.Diff.Merge(unstagedPreview.Diff)
		res.Truncated = res.Truncated || unstagedPreview.Truncated
		res.TooLarge = res.TooLarge || unstagedPreview.TooLarge
		res.SelectedWorktreeDeleted = unstagedPreview.SelectedWorktreeDeleted
		res.SelectedWorktreeModTime = unstagedPreview.SelectedWorktreeModTime
		res.SelectedWorktreeSize = unstagedPreview.SelectedWorktreeSize
		res.DiscardToken = unstagedPreview.DiscardToken
	}
	return res, nil
}

func (c *GitClient) previewWorkingSide(ctx context.Context, repoPath string, staged bool, onlyPath *string, expanded bool) (DiffPreview, error) {
	if onlyPath == nil {
		// Metadata-only summary from status (fast, no patch allocation)
		wc, err := c.Status(ctx, repoPath, "")
		if err != nil {
			return DiffPreview{}, err
		}
		var files []domain.FileDiff
		for _, fc := range wc.Files {
			if fc.Staged != staged {
				continue
			}
			s := staged
			var unt *bool
			if fc.Kind == domain.FileStatusKindUntracked {
				t := true
				unt = &t
			}
			files = append(files, domain.FileDiff{
				Path:      fc.Path,
				Hunks:     []domain.DiffHunk{},
				Staged:    &s,
				Untracked: unt,
			})
		}
		return DiffPreview{Diff: NewDiffSummary(files)}, nil
	}

	relPath := *onlyPath
	var preview DiffPreview
	var args []string
	if staged {
		if c.hasHeadCommit(ctx, repoPath) {
			args = []string{"diff", "--cached", "--no-ext-diff", "--no-color", "--unified=3", "--", literalPathspec(relPath)}
		} else {
			args = []string{"diff", "--cached", "--no-ext-diff", "--no-color", "--unified=3", EmptyTreeOID, "--", literalPathspec(relPath)}
		}
	} else {
		args = []string{"diff", "--full-index", "--no-ext-diff", "--no-color", "--unified=3", "--", literalPathspec(relPath)}
	}

	if !staged {
		if workdir, wdErr := c.Workdir(ctx, repoPath); wdErr == nil {
			abs := filepath.Join(workdir, filepath.FromSlash(relPath))
			info, statErr := os.Lstat(abs)
			if os.IsNotExist(statErr) {
				// Check if tracked & deleted in worktree
				if lsRes, lsErr := c.RunRead(ctx, repoPath, "ls-files", "--error-unmatch", "--", literalPathspec(relPath)); lsErr == nil && lsRes.ExitCode == 0 {
					preview.SelectedWorktreeDeleted = true
				}
			} else if statErr == nil {
				preview.SelectedWorktreeModTime = info.ModTime()
				preview.SelectedWorktreeSize = info.Size()
				if info.Size() > previewByteLimit(expanded) {
					preview.TooLarge = true
					preview.Truncated = true
					s := staged
					preview.Diff = NewDiffSummary([]domain.FileDiff{{Path: relPath, Hunks: []domain.DiffHunk{}, Staged: &s}})
					return preview, nil
				}
				// Check if untracked
				if lsRes, lsErr := c.RunRead(ctx, repoPath, "ls-files", "--error-unmatch", "--", literalPathspec(relPath)); lsErr == nil && lsRes.ExitCode != 0 {
					fd, ok := synthesizeUntrackedFileDiff(workdir, relPath)
					if ok {
						s := false
						fd.Staged = &s
						bounded, trunc, lc := boundFileDiff(fd, expanded)
						preview.Diff = NewDiffSummary([]domain.FileDiff{bounded})
						preview.Truncated = trunc
						preview.SelectedLineCounts = lc
						return preview, nil
					}
				}
			}
		}
	}

	diffRes, err := c.RunRead(ctx, repoPath, args...)
	if err != nil || diffRes.ExitCode != 0 {
		return DiffPreview{}, ClassifyGitError("diff", diffRes, err)
	}
	parsed, err := patch.ParseUnifiedDiff(diffRes.Stdout)
	if err != nil {
		return DiffPreview{}, err
	}
	if len(parsed) == 0 {
		return preview, nil
	}

	// Check blob sizes against preview limit
	file := parsed[0]
	s := staged
	file.Staged = &s
	if int64(len(diffRes.Stdout)) > previewByteLimit(expanded) {
		preview.TooLarge = true
		preview.Truncated = true
		file.Hunks = []domain.DiffHunk{}
		preview.Diff = NewDiffSummary([]domain.FileDiff{file})
		return preview, nil
	}

	bounded, trunc, lc := boundFileDiff(file, expanded)
	if !staged && !trunc && len(file.Hunks) > 0 && len(diffRes.Stdout) <= patch.MaxPartialPatchBytes {
		if gitDir, err := c.GitDir(ctx, repoPath); err == nil {
			preview.DiscardToken = patch.PartialToken(gitDir, false, diffRes.Stdout)
		}
	}
	preview.Diff = NewDiffSummary([]domain.FileDiff{bounded})
	preview.Truncated = trunc
	preview.SelectedLineCounts = lc
	return preview, nil
}

func (c *GitClient) previewObject(ctx context.Context, repoPath, oid string, isStash bool, onlyPath *string, expanded bool) (DiffPreview, error) {
	if onlyPath == nil {
		// Metadata-only file list
		res, err := c.RunRead(ctx, repoPath, "diff-tree", "--no-commit-id", "--name-only", "-r", "-M", "--root", "-z", oid)
		if err != nil || res.ExitCode != 0 {
			return DiffPreview{}, ClassifyGitError("diff-tree", res, err)
		}
		var files []domain.FileDiff
		seen := make(map[string]bool)
		for _, rec := range bytes.Split(res.Stdout, []byte{0}) {
			if len(rec) == 0 {
				continue
			}
			p := string(rec)
			seen[p] = true
			files = append(files, domain.FileDiff{Path: p, Hunks: []domain.DiffHunk{}})
		}
		if isStash {
			// Check 3rd parent (^3) untracked files in `git stash -u`
			unRes, unErr := c.RunRead(ctx, repoPath, "ls-tree", "--name-only", "-r", "-z", oid+"^3")
			if unErr == nil && unRes.ExitCode == 0 {
				for _, rec := range bytes.Split(unRes.Stdout, []byte{0}) {
					if len(rec) == 0 {
						continue
					}
					p := string(rec)
					if seen[p] {
						continue
					}
					t := true
					files = append(files, domain.FileDiff{Path: p, Hunks: []domain.DiffHunk{}, Untracked: &t})
				}
			}
		}
		return DiffPreview{Diff: NewDiffSummary(files)}, nil
	}

	relPath := *onlyPath
	res, err := c.RunRead(
		ctx, repoPath,
		"diff-tree", "-p", "--no-commit-id", "--no-ext-diff", "--no-color", "-M", "--root", oid, "--", literalPathspec(relPath),
	)
	if err != nil || res.ExitCode != 0 {
		return DiffPreview{}, ClassifyGitError("diff-tree", res, err)
	}
	parsed, err := patch.ParseUnifiedDiff(res.Stdout)
	if err != nil {
		return DiffPreview{}, err
	}
	if len(parsed) == 0 && isStash {
		// Try untracked 3rd parent (`oid^3:relPath`)
		blob, found, readErr := c.ReadFileAt(ctx, repoPath, oid+"^3", relPath, previewByteLimit(expanded))
		if readErr == nil && found {
			t := true
			fd := synthesizeAddedBlobDiff(relPath, blob)
			fd.Untracked = &t
			bounded, trunc, lc := boundFileDiff(fd, expanded)
			return DiffPreview{
				Diff:               NewDiffSummary([]domain.FileDiff{bounded}),
				Truncated:          trunc,
				SelectedLineCounts: lc,
			}, nil
		}
	}
	if len(parsed) == 0 {
		return DiffPreview{Diff: NewDiffSummary(nil)}, nil
	}
	bounded, trunc, lc := boundFileDiff(parsed[0], expanded)
	return DiffPreview{
		Diff:               NewDiffSummary([]domain.FileDiff{bounded}),
		Truncated:          trunc,
		SelectedLineCounts: lc,
	}, nil
}

func synthesizeAddedBlobDiff(relPath string, data []byte) domain.FileDiff {
	if bytes.IndexByte(data, 0) >= 0 {
		return domain.FileDiff{Path: relPath, Hunks: []domain.DiffHunk{}}
	}
	rawLines := splitTextLines(string(data))
	lines := make([]domain.DiffLine, 0, len(rawLines))
	for idx, content := range rawLines {
		n := uint32(idx + 1)
		lines = append(lines, domain.DiffLine{
			Kind:      domain.DiffLineAdded,
			Content:   content,
			NewLineNo: &n,
		})
	}
	var hunks []domain.DiffHunk
	if len(lines) > 0 {
		hunks = []domain.DiffHunk{{
			OldStart: 0,
			OldLines: 0,
			NewStart: 1,
			NewLines: uint32(len(lines)),
			Lines:    lines,
		}}
	}
	return domain.FileDiff{
		Path:      relPath,
		Additions: uint32(len(lines)),
		Hunks:     hunks,
	}
}

func boundFileDiff(file domain.FileDiff, expanded bool) (domain.FileDiff, bool, *[2]uint32) {
	lineLimit := previewLineLimit(expanded)
	charLimit := previewCharLimit(expanded)
	byteLimit := int(previewByteLimit(expanded))

	truncated := false
	emitted := 0
	totalBytes := 0
	boundedHunks := make([]domain.DiffHunk, 0, len(file.Hunks))

outer:
	for _, h := range file.Hunks {
		bh := domain.DiffHunk{
			OldStart: h.OldStart,
			OldLines: h.OldLines,
			NewStart: h.NewStart,
			NewLines: h.NewLines,
			Lines:    make([]domain.DiffLine, 0, len(h.Lines)),
		}
		for _, l := range h.Lines {
			if emitted >= lineLimit || totalBytes+len(l.Content) > byteLimit {
				truncated = true
				boundedHunks = append(boundedHunks, bh)
				break outer
			}
			totalBytes += len(l.Content)
			emitted++
			content := l.Content
			if utf8.RuneCountInString(content) > charLimit {
				truncated = true
				content = truncateRunes(content, charLimit)
			}
			l.Content = content
			bh.Lines = append(bh.Lines, l)
		}
		boundedHunks = append(boundedHunks, bh)
	}
	file.Hunks = boundedHunks
	lc := [2]uint32{file.Additions, file.Deletions}
	return file, truncated, &lc
}

func truncateRunes(s string, maxRunes int) string {
	if maxRunes <= 0 {
		return ""
	}
	count := 0
	for idx := range s {
		if count == maxRunes {
			return s[:idx]
		}
		count++
	}
	return s
}
