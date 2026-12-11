package gitcli

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
)

// LineCountKey identifies a file entry in LineCounts results.
type LineCountKey struct {
	Staged bool
	Path   string
}

// Status returns a WorkingCopy snapshot for repoPath using `git status --porcelain=v2 --branch -z`.
func (c *GitClient) Status(ctx context.Context, repoPath, repoID string) (domain.WorkingCopy, error) {
	res, err := c.RunRead(
		ctx, repoPath,
		"status", "--porcelain=v2", "--branch", "--untracked-files=all", "--renames", "-z",
	)
	if err != nil || res.ExitCode != 0 {
		return domain.WorkingCopy{}, ClassifyGitError("status", res, err)
	}

	wc := parsePorcelainV2Status(repoID, res.Stdout)
	if wc.SHA != "" && wc.Branch != "(detached)" && wc.Branch != "(unborn)" {
		msgRes, msgErr := c.RunRead(ctx, repoPath, "log", "-1", "--format=%B", "HEAD")
		if msgErr == nil && msgRes.ExitCode == 0 {
			trimmed := strings.TrimRight(string(msgRes.Stdout), " \t\r\n")
			wc.HeadMessage = &trimmed
		}
	}
	return wc, nil
}

func parsePorcelainV2Status(repoID string, raw []byte) domain.WorkingCopy {
	wc := domain.WorkingCopy{
		RepoID: repoID,
		Files:  []domain.FileChange{},
	}

	records := bytes.Split(raw, []byte{0})
	unborn := false
	for i := 0; i < len(records); i++ {
		rec := string(records[i])
		if rec == "" {
			continue
		}
		if strings.HasPrefix(rec, "# ") {
			switch {
			case strings.HasPrefix(rec, "# branch.oid "):
				oid := strings.TrimPrefix(rec, "# branch.oid ")
				if oid == "(initial)" {
					unborn = true
					wc.SHA = ""
				} else {
					wc.SHA = oid
				}
			case strings.HasPrefix(rec, "# branch.head "):
				head := strings.TrimPrefix(rec, "# branch.head ")
				if head == "(detached)" {
					wc.Branch = "(detached)"
				} else {
					wc.Branch = head
				}
			case strings.HasPrefix(rec, "# branch.upstream "):
				up := strings.TrimPrefix(rec, "# branch.upstream ")
				wc.Upstream = &up
			case strings.HasPrefix(rec, "# branch.ab "):
				ab := strings.TrimPrefix(rec, "# branch.ab ")
				parts := strings.Fields(ab)
				if len(parts) >= 2 {
					if a, err := strconv.ParseUint(strings.TrimPrefix(parts[0], "+"), 10, 32); err == nil {
						wc.Ahead = uint32(a)
					}
					if b, err := strconv.ParseUint(strings.TrimPrefix(parts[1], "-"), 10, 32); err == nil {
						wc.Behind = uint32(b)
					}
				}
			}
			continue
		}

		switch rec[0] {
		case '1':
			// Format: 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
			fields := strings.SplitN(rec, " ", 9)
			if len(fields) < 9 {
				continue
			}
			xy := fields[1]
			path := fields[8]
			if len(xy) >= 2 && path != "" {
				if kind, ok := porcelainIndexKind(xy[0]); ok {
					wc.Files = append(wc.Files, domain.FileChange{
						Path:   path,
						Kind:   kind,
						Staged: true,
					})
				}
				if kind, ok := porcelainWorktreeKind(xy[1]); ok {
					wc.Files = append(wc.Files, domain.FileChange{
						Path:   path,
						Kind:   kind,
						Staged: false,
					})
				}
			}
		case '2':
			// Format: 2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>\0<origPath>
			fields := strings.SplitN(rec, " ", 10)
			if len(fields) < 10 {
				continue
			}
			xy := fields[1]
			path := fields[9]
			var origPath string
			if i+1 < len(records) {
				i++
				origPath = string(records[i])
			}
			if len(xy) >= 2 && path != "" {
				if kind, ok := porcelainIndexKind(xy[0]); ok {
					var oldPtr *string
					if origPath != "" {
						op := origPath
						oldPtr = &op
					}
					wc.Files = append(wc.Files, domain.FileChange{
						Path:    path,
						OldPath: oldPtr,
						Kind:    kind,
						Staged:  true,
					})
				}
				if kind, ok := porcelainWorktreeKind(xy[1]); ok {
					var oldPtr *string
					if kind == domain.FileStatusKindRenamed && origPath != "" {
						op := origPath
						oldPtr = &op
					}
					wc.Files = append(wc.Files, domain.FileChange{
						Path:    path,
						OldPath: oldPtr,
						Kind:    kind,
						Staged:  false,
					})
				}
			}
		case 'u':
			// Unmerged entry: u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>
			fields := strings.SplitN(rec, " ", 11)
			if len(fields) < 11 {
				continue
			}
			path := fields[10]
			if path != "" {
				wc.Files = append(wc.Files, domain.FileChange{
					Path:   path,
					Kind:   domain.FileStatusKindModified,
					Staged: false,
				})
			}
		case '?':
			if len(rec) > 2 {
				path := rec[2:]
				wc.Files = append(wc.Files, domain.FileChange{
					Path:   path,
					Kind:   domain.FileStatusKindUntracked,
					Staged: false,
				})
			}
		}
	}

	if unborn && wc.Branch == "" {
		wc.Branch = "main"
	}
	if wc.Branch == "(detached)" {
		wc.Upstream = nil
		wc.Ahead = 0
		wc.Behind = 0
	}
	return wc
}

func porcelainIndexKind(x byte) (domain.FileStatusKind, bool) {
	switch x {
	case 'A':
		return domain.FileStatusKindAdded, true
	case 'D':
		return domain.FileStatusKindDeleted, true
	case 'R':
		return domain.FileStatusKindRenamed, true
	case 'C':
		return domain.FileStatusKindCopied, true
	case 'M', 'T':
		return domain.FileStatusKindModified, true
	default:
		return "", false
	}
}

func porcelainWorktreeKind(y byte) (domain.FileStatusKind, bool) {
	switch y {
	case 'A', '?':
		return domain.FileStatusKindUntracked, true
	case 'D':
		return domain.FileStatusKindDeleted, true
	case 'R':
		return domain.FileStatusKindRenamed, true
	case 'C':
		return domain.FileStatusKindCopied, true
	case 'M', 'T':
		return domain.FileStatusKindModified, true
	default:
		return "", false
	}
}

// EnsureClean refuses when the index or worktree has any modified, staged, or untracked files.
func (c *GitClient) EnsureClean(ctx context.Context, repoPath string) error {
	res, err := c.RunRead(ctx, repoPath, "status", "--porcelain=v2", "--untracked-files=all", "-z")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("status", res, err)
	}
	if len(bytes.Trim(res.Stdout, "\x00")) > 0 {
		return domain.NewProtocolError(
			errcodes.GitDirtyWorktree,
			"working copy is not clean — commit or stash your changes first",
		)
	}
	return nil
}

// ClassifyDirty reports whether the repo has staged, unstaged, or untracked changes.
func (c *GitClient) ClassifyDirty(ctx context.Context, repoPath string) (staged, unstaged, untracked bool, err error) {
	res, runErr := c.RunRead(ctx, repoPath, "status", "--porcelain=v2", "--untracked-files=normal", "-z")
	if runErr != nil || res.ExitCode != 0 {
		return false, false, false, ClassifyGitError("status", res, runErr)
	}
	records := bytes.Split(res.Stdout, []byte{0})
	for i := 0; i < len(records); i++ {
		rec := string(records[i])
		if rec == "" {
			continue
		}
		switch rec[0] {
		case '?':
			untracked = true
		case 'u':
			unstaged = true
		case '1', '2':
			fields := strings.SplitN(rec, " ", 3)
			if len(fields) >= 2 && len(fields[1]) >= 2 {
				if fields[1][0] != '.' {
					staged = true
				}
				if fields[1][1] != '.' {
					unstaged = true
				}
			}
			if rec[0] == '2' && i+1 < len(records) {
				i++
			}
		}
	}
	return staged, unstaged, untracked, nil
}

// LineCounts computes line additions/deletions for working copy changes within budget (<= 64 files).
func (c *GitClient) LineCounts(ctx context.Context, repoPath string, files []domain.FileChange) (map[LineCountKey][2]uint32, error) {
	const maxFiles = 64
	counts := make(map[LineCountKey][2]uint32)
	if len(files) == 0 || len(files) > maxFiles {
		return counts, nil
	}

	resUnstaged, err := c.RunRead(ctx, repoPath, "diff", "--numstat", "--no-renames", "-z")
	if err != nil || resUnstaged.ExitCode != 0 {
		return nil, ClassifyGitError("diff", resUnstaged, err)
	}
	parseNumstatZ(resUnstaged.Stdout, false, counts)

	resStaged, err := c.RunRead(ctx, repoPath, "diff", "--cached", "--numstat", "--no-renames", "-z")
	if err != nil || resStaged.ExitCode != 0 {
		return nil, ClassifyGitError("diff", resStaged, err)
	}
	parseNumstatZ(resStaged.Stdout, true, counts)
	return counts, nil
}

func parseNumstatZ(raw []byte, staged bool, out map[LineCountKey][2]uint32) {
	records := bytes.Split(raw, []byte{0})
	for _, rec := range records {
		if len(rec) == 0 {
			continue
		}
		// Format: "<add>\t<del>\t<path>"
		parts := strings.SplitN(string(rec), "\t", 3)
		if len(parts) != 3 {
			continue
		}
		if parts[0] == "-" || parts[1] == "-" {
			// Binary file
			continue
		}
		add, err1 := strconv.ParseUint(parts[0], 10, 32)
		del, err2 := strconv.ParseUint(parts[1], 10, 32)
		if err1 != nil || err2 != nil {
			continue
		}
		out[LineCountKey{Staged: staged, Path: parts[2]}] = [2]uint32{uint32(add), uint32(del)}
	}
}

// StagePaths stages the specified repository-relative paths.
func (c *GitClient) StagePaths(ctx context.Context, repoPath string, paths []string) error {
	if len(paths) == 0 {
		return nil
	}
	for _, p := range paths {
		if err := RejectEscapingSyntax(p); err != nil {
			return err
		}
	}
	stdin := buildNULPathspec(paths)
	res, err := c.RunWriteWithStdin(ctx, repoPath, stdin, "add", "--pathspec-from-file=-", "--pathspec-file-nul")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("add", res, err)
	}
	return nil
}

// UnstagePaths unstages the specified repository-relative paths (compatible with unborn HEAD).
func (c *GitClient) UnstagePaths(ctx context.Context, repoPath string, paths []string) error {
	if len(paths) == 0 {
		return nil
	}
	for _, p := range paths {
		if err := RejectEscapingSyntax(p); err != nil {
			return err
		}
	}
	hasHead := c.hasHeadCommit(ctx, repoPath)
	stdin := buildNULPathspec(paths)
	var args []string
	if hasHead {
		args = []string{"reset", "-q", "HEAD", "--pathspec-from-file=-", "--pathspec-file-nul"}
	} else {
		args = []string{"rm", "--cached", "-q", "--pathspec-from-file=-", "--pathspec-file-nul"}
	}
	res, err := c.RunWriteWithStdin(ctx, repoPath, stdin, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("unstage", res, err)
	}
	return nil
}

// StageAll stages all modified, deleted, and untracked files (`git add -A`).
func (c *GitClient) StageAll(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "add", "-A")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("add", res, err)
	}
	return nil
}

// DiscardWorktreeChanges discards unstaged worktree modifications or deletes untracked paths safely.
func (c *GitClient) DiscardWorktreeChanges(ctx context.Context, repoPath string, paths []string) error {
	if len(paths) == 0 {
		return nil
	}
	workdir, err := c.Workdir(ctx, repoPath)
	if err != nil {
		return err
	}
	for _, p := range paths {
		if err := EnsurePathInWorkdir(workdir, p); err != nil {
			return err
		}
	}

	// Inspect current status to separate conflicted, untracked, and tracked paths.
	statusRes, err := c.RunRead(ctx, repoPath, "status", "--porcelain=v2", "--untracked-files=all", "-z")
	if err != nil || statusRes.ExitCode != 0 {
		return ClassifyGitError("status", statusRes, err)
	}

	conflicted := make(map[string]bool)
	untracked := make(map[string]bool)
	trackedDirty := make(map[string]bool)

	records := bytes.Split(statusRes.Stdout, []byte{0})
	for i := 0; i < len(records); i++ {
		rec := string(records[i])
		if rec == "" {
			continue
		}
		switch rec[0] {
		case 'u':
			fields := strings.SplitN(rec, " ", 11)
			if len(fields) == 11 {
				conflicted[fields[10]] = true
			}
		case '?':
			if len(rec) > 2 {
				untracked[rec[2:]] = true
			}
		case '1':
			fields := strings.SplitN(rec, " ", 9)
			if len(fields) == 9 && len(fields[1]) >= 2 && fields[1][1] != '.' {
				trackedDirty[fields[8]] = true
			}
		case '2':
			fields := strings.SplitN(rec, " ", 10)
			if len(fields) == 10 && len(fields[1]) >= 2 && fields[1][1] != '.' {
				trackedDirty[fields[9]] = true
			}
			if i+1 < len(records) {
				i++
			}
		}
	}

	var toRestore []string
	var toRemove []string
	for _, p := range paths {
		if conflicted[p] {
			return domain.NewProtocolErrorWith(
				errcodes.GitDiscardConflicted,
				fmt.Sprintf("resolve conflicts before discarding: %s", p),
				domain.ErrorParam{Key: "path", Value: p},
			)
		}
		if untracked[p] {
			toRemove = append(toRemove, p)
		} else if trackedDirty[p] {
			toRestore = append(toRestore, p)
		}
	}

	if len(toRestore) > 0 {
		res, err := c.RunWriteWithStdin(ctx, repoPath, buildNULPathspec(toRestore),
			"checkout", "--pathspec-from-file=-", "--pathspec-file-nul")
		if err != nil || res.ExitCode != 0 {
			return ClassifyGitError("checkout", res, err)
		}
	}

	for i, p := range toRemove {
		abs := filepath.Join(workdir, filepath.FromSlash(p))
		if err := os.RemoveAll(abs); err != nil && !os.IsNotExist(err) {
			detail := fmt.Sprintf("restored %d tracked paths, removed %d of %d untracked paths; removing %s: %v",
				len(toRestore), i, len(toRemove), p, err)
			return domain.NewUnknownErrorWith(errcodes.GitFSError, detail,
				domain.ErrorParam{Key: "error", Value: detail}).WithCause(err)
		}
	}
	return nil
}

// IgnorePath appends pattern to <workdir>/.gitignore idempotently.
func (c *GitClient) IgnorePath(ctx context.Context, repoPath, pattern string) error {
	trimmed := strings.TrimSpace(pattern)
	if trimmed == "" || strings.ContainsAny(trimmed, "\r\n\x00") {
		return domain.NewProtocolError(errcodes.GitInvalidIgnorePattern, "invalid ignore pattern")
	}
	workdir, err := c.Workdir(ctx, repoPath)
	if err != nil {
		return err
	}
	gitignorePath := filepath.Join(workdir, ".gitignore")
	existing, err := os.ReadFile(gitignorePath)
	if err != nil && !os.IsNotExist(err) {
		return domain.NewUnknownErrorWith(
			errcodes.GitReadGitignore,
			fmt.Sprintf("read .gitignore: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}

	for _, line := range strings.Split(strings.ReplaceAll(string(existing), "\r\n", "\n"), "\n") {
		if strings.TrimSpace(line) == trimmed {
			return nil
		}
	}

	var out bytes.Buffer
	out.Write(existing)
	if len(existing) > 0 && existing[len(existing)-1] != '\n' {
		out.WriteByte('\n')
	}
	out.WriteString(trimmed)
	out.WriteByte('\n')

	if err := os.WriteFile(gitignorePath, out.Bytes(), 0o644); err != nil {
		return domain.NewUnknownErrorWith(
			errcodes.GitWriteGitignore,
			fmt.Sprintf("write .gitignore: %v", err),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return nil
}

// PreviewPartial builds a partial-staging hunk preview and snapshot token for relPath.
func (c *GitClient) PreviewPartial(ctx context.Context, repoPath, relPath string, staged bool) (*patch.Preview, error) {
	snap, err := c.partialSnapshot(ctx, repoPath, relPath, staged)
	if err != nil {
		return nil, err
	}
	return &snap.Preview, nil
}

// ApplyPartial applies selected lines from a partial-staging preview to the Git index.
func (c *GitClient) ApplyPartial(ctx context.Context, repoPath, relPath string, staged bool, sel patch.Selection) error {
	if err := RejectEscapingSyntax(relPath); err != nil {
		return err
	}
	key := c.lockKey(ctx, repoPath)
	return c.locker.WithWriteLock(ctx, key, func() error {
		snap, err := c.partialSnapshotLocked(ctx, repoPath, relPath, staged)
		if err != nil {
			return err
		}
		if sel.Lines == nil && sel.Hunk >= 0 && sel.Hunk < len(snap.Preview.Hunks) {
			sel.Lines = patch.AllHunkLineIndices(snap.Preview.Hunks[sel.Hunk])
		}
		builtPatch, err := patch.BuildPartialPatch(snap, sel)
		if err != nil {
			return err
		}
		return RetryIndexLock(ctx, func() error {
			spec := c.builder.Build(repoPath, false, false, "apply", "--cached", "--whitespace=nowarn", "-")
			spec.Stdin = strings.NewReader(builtPatch)
			res, runErr := c.runner.Run(ctx, spec)
			if runErr == nil && res.ExitCode != 0 && IsIndexLockError(string(res.Stderr)) {
				return domain.NewProtocolError(errcodes.GitIndexLocked, strings.TrimSpace(string(res.Stderr)))
			}
			if runErr != nil || res.ExitCode != 0 {
				return ClassifyGitError("apply", res, runErr)
			}
			return nil
		})
	})
}

// DiscardPartial reverts selected unstaged lines/hunk from relPath in the worktree relative to the index.
func (c *GitClient) DiscardPartial(ctx context.Context, repoPath, relPath string, sel patch.Selection) error {
	if err := RejectEscapingSyntax(relPath); err != nil {
		return err
	}
	key := c.lockKey(ctx, repoPath)
	return c.locker.WithWriteLock(ctx, key, func() error {
		snap, err := c.partialSnapshotLocked(ctx, repoPath, relPath, false)
		if err != nil {
			return err
		}
		if sel.Lines == nil && sel.Hunk >= 0 && sel.Hunk < len(snap.Preview.Hunks) {
			sel.Lines = patch.AllHunkLineIndices(snap.Preview.Hunks[sel.Hunk])
		}
		builtPatch, err := patch.BuildPartialPatch(snap, sel)
		if err != nil {
			return err
		}
		return RetryIndexLock(ctx, func() error {
			spec := c.builder.Build(repoPath, false, false, "apply", "--reverse", "--whitespace=nowarn", "-")
			spec.Stdin = strings.NewReader(builtPatch)
			res, runErr := c.runner.Run(ctx, spec)
			if runErr == nil && res.ExitCode != 0 && IsIndexLockError(string(res.Stderr)) {
				return domain.NewProtocolError(errcodes.GitIndexLocked, strings.TrimSpace(string(res.Stderr)))
			}
			if runErr != nil || res.ExitCode != 0 {
				return ClassifyGitError("apply", res, runErr)
			}
			return nil
		})
	})
}

func (c *GitClient) partialSnapshot(ctx context.Context, repoPath, relPath string, staged bool) (*patch.Snapshot, error) {
	if err := RejectEscapingSyntax(relPath); err != nil {
		return nil, err
	}
	key := c.lockKey(ctx, repoPath)
	var snap *patch.Snapshot
	err := c.locker.WithReadLock(ctx, key, func() error {
		var sErr error
		snap, sErr = c.partialSnapshotLocked(ctx, repoPath, relPath, staged)
		return sErr
	})
	return snap, err
}

func (c *GitClient) partialSnapshotLocked(ctx context.Context, repoPath, relPath string, staged bool) (*patch.Snapshot, error) {
	gitDirSpec := c.builder.Build(repoPath, true, false, "rev-parse", "--path-format=absolute", "--git-dir")
	gitDirRes, gitDirErr := c.runner.Run(ctx, gitDirSpec)
	if gitDirErr != nil || gitDirRes.ExitCode != 0 {
		return nil, ClassifyGitError("rev-parse", gitDirRes, gitDirErr)
	}
	gitDir := strings.TrimSpace(string(gitDirRes.Stdout))

	var args []string
	if staged {
		args = []string{"diff", "--cached", "-R", "--no-ext-diff", "--no-color", "--full-index", "--unified=3", "--", literalPathspec(relPath)}
	} else {
		args = []string{"diff", "--no-ext-diff", "--no-color", "--full-index", "--unified=3", "--", literalPathspec(relPath)}
	}
	spec := c.builder.Build(repoPath, true, false, args...)
	res, err := c.runner.Run(ctx, spec)
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("diff", res, err)
	}
	return patch.ParsePartialSnapshot(gitDir, staged, relPath, res.Stdout)
}

func (c *GitClient) hasHeadCommit(ctx context.Context, repoPath string) bool {
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "--verify", "HEAD")
	return err == nil && res.ExitCode == 0
}

func buildNULPathspec(paths []string) *bytes.Reader {
	var buf bytes.Buffer
	for _, p := range paths {
		buf.WriteString(literalPathspec(p))
		buf.WriteByte(0)
	}
	return bytes.NewReader(buf.Bytes())
}

func literalPathspec(p string) string {
	return ":(literal)" + p
}

func indexSnapshotHash(raw []byte) string {
	sum := sha256.Sum256(raw)
	return hex.EncodeToString(sum[:])
}
