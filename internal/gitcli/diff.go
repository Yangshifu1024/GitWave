package gitcli

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/batch"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
)

// EmptyTreeOID is Git's well-known empty tree SHA-1 used when diffing against an unborn HEAD.
const EmptyTreeOID = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"

// DiffSummary aggregates per-file diffs and total line counts.
type DiffSummary struct {
	Files          []domain.FileDiff `json:"files"`
	TotalAdditions uint32            `json:"total_additions"`
	TotalDeletions uint32            `json:"total_deletions"`
}

// NewDiffSummary constructs a DiffSummary from files.
func NewDiffSummary(files []domain.FileDiff) DiffSummary {
	if files == nil {
		files = []domain.FileDiff{}
	}
	var add, del uint32
	for _, f := range files {
		add += f.Additions
		del += f.Deletions
	}
	return DiffSummary{
		Files:          files,
		TotalAdditions: add,
		TotalDeletions: del,
	}
}

// Merge appends files from other into s and recomputes totals.
func (s DiffSummary) Merge(other DiffSummary) DiffSummary {
	merged := make([]domain.FileDiff, 0, len(s.Files)+len(other.Files))
	merged = append(merged, s.Files...)
	merged = append(merged, other.Files...)
	return NewDiffSummary(merged)
}

// MergeDedupByPath appends files from other whose paths are not already in s.
func (s DiffSummary) MergeDedupByPath(other DiffSummary) DiffSummary {
	seen := make(map[string]struct{}, len(s.Files))
	merged := make([]domain.FileDiff, 0, len(s.Files)+len(other.Files))
	for _, f := range s.Files {
		seen[f.Path] = struct{}{}
		merged = append(merged, f)
	}
	for _, f := range other.Files {
		if _, ok := seen[f.Path]; !ok {
			seen[f.Path] = struct{}{}
			merged = append(merged, f)
		}
	}
	return NewDiffSummary(merged)
}

// MarkStaged sets Staged on every file in the summary.
func (s DiffSummary) MarkStaged(staged bool) DiffSummary {
	for i := range s.Files {
		v := staged
		s.Files[i].Staged = &v
	}
	return s
}

// DiffWorkdirToIndex diffs the working tree against the index (including untracked text files).
func (c *GitClient) DiffWorkdirToIndex(ctx context.Context, repoPath string) (DiffSummary, error) {
	res, err := c.RunRead(ctx, repoPath, "diff", "--no-ext-diff", "--no-color", "-M", "--unified=3")
	if err != nil || res.ExitCode != 0 {
		return DiffSummary{}, ClassifyGitError("diff", res, err)
	}
	files, err := patch.ParseUnifiedDiff(res.Stdout)
	if err != nil {
		return DiffSummary{}, err
	}

	// Include untracked files similarly to libgit2 show_untracked_content(true).
	untrackedPaths, err := c.listUntrackedPaths(ctx, repoPath)
	if err == nil && len(untrackedPaths) > 0 {
		workdir, wdErr := c.Workdir(ctx, repoPath)
		if wdErr == nil {
			for _, relPath := range untrackedPaths {
				fd, ok := synthesizeUntrackedFileDiff(workdir, relPath)
				if ok {
					files = append(files, fd)
				}
			}
		}
	}
	return NewDiffSummary(files), nil
}

// DiffIndexToHead diffs the staged index against HEAD (or EmptyTreeOID when HEAD is unborn).
func (c *GitClient) DiffIndexToHead(ctx context.Context, repoPath string) (DiffSummary, error) {
	var args []string
	if c.hasHeadCommit(ctx, repoPath) {
		args = []string{"diff", "--cached", "--no-ext-diff", "--no-color", "-M", "--unified=3"}
	} else {
		args = []string{"diff", "--cached", "--no-ext-diff", "--no-color", "-M", "--unified=3", EmptyTreeOID}
	}
	res, err := c.RunRead(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return DiffSummary{}, ClassifyGitError("diff", res, err)
	}
	files, err := patch.ParseUnifiedDiff(res.Stdout)
	if err != nil {
		return DiffSummary{}, err
	}
	return NewDiffSummary(files), nil
}

// DiffCommitVsParent diffs oid against its first parent (or empty tree via --root).
func (c *GitClient) DiffCommitVsParent(ctx context.Context, repoPath, oid string) (DiffSummary, error) {
	res, err := c.RunRead(
		ctx, repoPath,
		"diff-tree", "-p", "-m", "--first-parent", "--no-commit-id", "--no-ext-diff", "--no-color", "-M", "--root", oid,
	)
	if err != nil || res.ExitCode != 0 {
		return DiffSummary{}, ClassifyGitError("diff-tree", res, err)
	}
	files, err := patch.ParseUnifiedDiff(res.Stdout)
	if err != nil {
		return DiffSummary{}, err
	}
	return NewDiffSummary(files), nil
}

// DiffPaths diffs two arbitrary commits (fromOID -> toOID).
func (c *GitClient) DiffPaths(ctx context.Context, repoPath, fromOID, toOID string) ([]domain.FileDiff, error) {
	res, err := c.RunRead(
		ctx, repoPath,
		"diff-tree", "-p", "--no-commit-id", "--no-ext-diff", "--no-color", "-M", fromOID, toOID,
	)
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("diff-tree", res, err)
	}
	return patch.ParseUnifiedDiff(res.Stdout)
}

// ReadFileAt reads a blob at `<rev>:<relPath>` via persistent CatFilePool, enforcing maxBytes if > 0.
// An empty rev (or ":0") reads the staged index entry; ":1"/":2"/":3" read merge conflict stages.
// Returns (bytes, found, error).
func (c *GitClient) ReadFileAt(ctx context.Context, repoPath, rev, relPath string, maxBytes int64) ([]byte, bool, error) {
	if err := RejectEscapingSyntax(relPath); err != nil {
		return nil, false, err
	}
	if strings.ContainsAny(rev, "\r\n\x00") {
		return nil, false, invalidRevErr(rev)
	}
	var (
		spec       string
		indexStage bool
	)
	switch rev {
	case "":
		spec = ":0:" + relPath
		indexStage = true
	case ":0", ":1", ":2", ":3":
		spec = rev + ":" + relPath
		indexStage = true
	default:
		if strings.ContainsRune(rev, ':') {
			return nil, false, invalidRevErr(rev)
		}
		spec = rev + ":" + relPath
	}
	if indexStage {
		return c.readIndexBlob(ctx, repoPath, spec, maxBytes)
	}
	data, hdr, err := c.catFile.Read(ctx, repoPath, spec, maxBytes)
	if err != nil {
		if errors.Is(err, batch.ErrObjectTooLarge) {
			return nil, true, domain.NewProtocolError(errcodes.GitError, err.Error()).WithCause(err)
		}
		return nil, false, domain.NewUnknownErrorWith(
			errcodes.GitError,
			err.Error(),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	if hdr.Missing {
		return nil, false, nil
	}
	return data, true, nil
}

func (c *GitClient) readIndexBlob(ctx context.Context, repoPath, spec string, maxBytes int64) ([]byte, bool, error) {
	if maxBytes > 0 {
		szRes, szErr := c.RunRead(ctx, repoPath, "cat-file", "-s", spec)
		if szErr != nil {
			return nil, false, ClassifyGitError("cat-file", szRes, szErr)
		}
		if szRes.ExitCode != 0 {
			return nil, false, nil
		}
		var sz int64
		if _, parseErr := fmt.Sscan(strings.TrimSpace(string(szRes.Stdout)), &sz); parseErr == nil && sz > maxBytes {
			return nil, true, domain.NewProtocolError(errcodes.GitError, batch.ErrObjectTooLarge.Error())
		}
	}
	res, err := c.RunRead(ctx, repoPath, "cat-file", "blob", spec)
	if err != nil {
		return nil, false, ClassifyGitError("cat-file", res, err)
	}
	if res.ExitCode != 0 {
		return nil, false, nil
	}
	return res.Stdout, true, nil
}

func invalidRevErr(rev string) error {
	return domain.NewProtocolErrorWith(
		errcodes.GitCannotResolveRef,
		fmt.Sprintf("invalid revision %q", rev),
		domain.ErrorParam{Key: "ref", Value: rev},
		domain.ErrorParam{Key: "error", Value: "invalid revision"},
	)
}

func (c *GitClient) listUntrackedPaths(ctx context.Context, repoPath string) ([]string, error) {
	res, err := c.RunRead(ctx, repoPath, "ls-files", "--others", "--exclude-standard", "-z")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("ls-files", res, err)
	}
	var out []string
	for _, rec := range bytes.Split(res.Stdout, []byte{0}) {
		if len(rec) > 0 {
			out = append(out, string(rec))
		}
	}
	return out, nil
}

func synthesizeUntrackedFileDiff(workdir, relPath string) (domain.FileDiff, bool) {
	abs := filepath.Join(workdir, filepath.FromSlash(relPath))
	info, err := os.Lstat(abs)
	if err != nil || !info.Mode().IsRegular() {
		return domain.FileDiff{}, false
	}
	if info.Size() > 2*1024*1024 {
		return domain.FileDiff{Path: relPath, Hunks: []domain.DiffHunk{}}, true
	}
	data, err := os.ReadFile(abs)
	if err != nil {
		return domain.FileDiff{}, false
	}
	if bytes.IndexByte(data, 0) >= 0 {
		// Binary untracked file: metadata-only FileDiff
		return domain.FileDiff{Path: relPath, Hunks: []domain.DiffHunk{}}, true
	}
	rawLines := splitTextLines(string(data))
	lines := make([]domain.DiffLine, 0, len(rawLines))
	for idx, content := range rawLines {
		n := uint32(idx + 1)
		lines = append(lines, domain.DiffLine{
			Kind:      domain.DiffLineAdded,
			Content:   content,
			OldLineNo: nil,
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
	} else {
		hunks = []domain.DiffHunk{}
	}
	return domain.FileDiff{
		Path:      relPath,
		Additions: uint32(len(lines)),
		Hunks:     hunks,
	}, true
}

func splitTextLines(s string) []string {
	if s == "" {
		return nil
	}
	s = strings.TrimSuffix(s, "\n")
	parts := strings.Split(s, "\n")
	for i := range parts {
		parts[i] = strings.TrimSuffix(parts[i], "\r")
	}
	return parts
}
