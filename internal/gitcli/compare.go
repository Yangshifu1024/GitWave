package gitcli

import (
	"bytes"
	"context"
	"errors"
	"strconv"
	"strings"
	"sync"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

// RefComparison pins both ends so a moving branch cannot change a selected file's patch.
type RefComparison struct {
	Base, Target string
	Files        []domain.FileSummary
	TooLarge     bool
}

const comparisonFileLimit = 50_000

type previewBuffer struct {
	mu       sync.Mutex
	data     bytes.Buffer
	limit    int
	exceeded bool
	stop     context.CancelFunc
}

func (b *previewBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.exceeded {
		return len(p), nil
	}
	room := b.limit - b.data.Len()
	if len(p) > room {
		b.exceeded = true
		b.data.Write(p[:room])
		b.stop()
	} else {
		b.data.Write(p)
	}
	return len(p), nil
}

// limitedRead stops Git as soon as the output budget is exceeded, before parsing a patch.
func (c *GitClient) limitedRead(ctx context.Context, repo string, limit int, args ...string) ([]byte, bool, error) {
	run, cancel := context.WithCancel(ctx)
	defer cancel()
	out := previewBuffer{limit: limit, stop: cancel}
	var output []byte
	var exceeded bool
	stderr := cappedBuffer{max: 64 << 10}
	err := c.locker.WithReadLock(ctx, c.lockKey(ctx, repo), func() error {
		spec := c.builder.Build(repo, true, false, args...)
		spec.WaitForOutput = true
		code, err := c.runner.RunStream(run, spec, &out, &stderr)
		out.mu.Lock()
		defer out.mu.Unlock()
		exceeded = out.exceeded
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if exceeded {
			return nil
		}
		if err != nil || code != 0 {
			return ClassifyGitError(args[0], oscommands.Result{ExitCode: code, Stderr: stderr.bytes()}, err)
		}
		output = out.data.Bytes() // successful WaitForOutput drained stdout to EOF
		return nil
	})
	return output, exceeded, err
}

func (c *GitClient) CompareRefs(ctx context.Context, repo, base, target string, threeDot bool) (RefComparison, error) {
	from, err := c.ResolveRefOID(ctx, repo, base)
	if err != nil {
		return RefComparison{}, err
	}
	to, err := c.ResolveRefOID(ctx, repo, target)
	if err != nil {
		return RefComparison{}, err
	}
	if threeDot {
		res, err := c.RunRead(ctx, repo, "merge-base", from, to)
		if err != nil || res.ExitCode != 0 {
			return RefComparison{}, ClassifyGitError("merge-base", res, err)
		}
		from = strings.TrimSpace(string(res.Stdout))
	}
	result := RefComparison{Base: from, Target: to}
	list := func(format string) ([]byte, bool, error) {
		return c.limitedRead(ctx, repo, 8<<20, "diff", "--no-ext-diff", "--no-textconv", format, "-M", "-z", from, to, "--")
	}
	names, tooLarge, err := list("--name-status")
	// Each file has at least two NUL-delimited fields. Count parsed rows for the exact cap.
	if err != nil {
		return RefComparison{}, err
	}
	if tooLarge || bytes.Count(names, []byte{0}) > 3*comparisonFileLimit {
		result.TooLarge = true
		return result, nil
	}
	stats, tooLarge, err := list("--numstat")
	if err != nil || tooLarge {
		result.TooLarge = tooLarge
		return result, err
	}
	result.Files = mergeCommitFileSummaries(names, stats)
	if len(result.Files) > comparisonFileLimit {
		result.Files = nil
		result.TooLarge = true
	}
	return result, nil
}

// ComparisonPatch loads only the selected pair of paths (including both names for a rename).
// Empty base is the root commit case in file history.
func (c *GitClient) ComparisonPatch(ctx context.Context, repo, base, target string, file domain.FileSummary) (DiffPreview, error) {
	if !acceptHistorySHA(target) || (base != "" && !acceptHistorySHA(base)) {
		return DiffPreview{}, invalidRevErr(target)
	}
	args := []string{"diff", "--no-ext-diff", "--no-textconv", "--no-color", "-M", base, target}
	if base == "" {
		args = []string{"diff-tree", "--root", "-r", "-p", "--no-commit-id", "--no-ext-diff", "--no-textconv", "--no-color", "-M", target}
	}
	args = append(args, "--")
	if err := RejectEscapingSyntax(file.Path); err != nil {
		return DiffPreview{}, err
	}
	if file.OldPath != nil {
		if err := RejectEscapingSyntax(*file.OldPath); err != nil {
			return DiffPreview{}, err
		}
		args = append(args, literalPathspec(*file.OldPath))
	}
	args = append(args, literalPathspec(file.Path))
	raw, large, err := c.limitedRead(ctx, repo, int(previewByteLimit(false)), args...)
	if err != nil || large {
		return DiffPreview{TooLarge: large, Truncated: large}, err
	}
	files, err := patch.ParseUnifiedDiff(raw)
	if err != nil {
		return DiffPreview{}, err
	}
	for _, f := range files {
		if f.Path != file.Path && len(files) > 1 {
			continue
		}
		bounded, truncated, counts := boundFileDiff(f, false)
		return DiffPreview{Diff: NewDiffSummary([]domain.FileDiff{bounded}), Truncated: truncated, SelectedLineCounts: counts}, nil
	}
	return DiffPreview{}, nil
}

type FileHistoryPage struct {
	Head         string
	Commits      []domain.CommitSummary
	More         bool
	PreviousPath string
}

// FileHistory pages against one pinned HEAD and uses the same literal pathspec as the preview.
func (c *GitClient) FileHistory(ctx context.Context, repo, path, head string, offset int) (FileHistoryPage, error) {
	if err := RejectEscapingSyntax(path); err != nil {
		return FileHistoryPage{}, err
	}
	if offset < 0 {
		return FileHistoryPage{}, errors.New("negative history offset")
	}
	if head == "" {
		var err error
		head, err = c.ResolveRefOID(ctx, repo, "HEAD")
		if err != nil {
			return FileHistoryPage{}, err
		}
	} else if !acceptHistorySHA(head) {
		return FileHistoryPage{}, invalidRevErr(head)
	}
	const pageSize = 100
	res, err := c.RunRead(ctx, repo, "log", "--skip="+strconv.Itoa(offset), "-n", strconv.Itoa(pageSize+1), "--format="+logFormat, head, "--", literalPathspec(path))
	if err != nil || res.ExitCode != 0 {
		return FileHistoryPage{}, ClassifyGitError("log", res, err)
	}
	rows := parseCommitLogRecords(res.Stdout)
	result := FileHistoryPage{Head: head, Commits: rows}
	if len(rows) > pageSize {
		result.Commits = rows[:pageSize]
		result.More = true
		return result, nil
	}
	if len(rows) > 0 {
		oldest := rows[len(rows)-1]
		if len(oldest.Parents) > 0 {
			names, large, err := c.limitedRead(ctx, repo, 8<<20, "diff", "--name-status", "-z", "--diff-filter=R", "-M", oldest.Parents[0], oldest.SHA, "--")
			if err != nil {
				return FileHistoryPage{}, err
			}
			if !large {
				for _, f := range mergeCommitFileSummaries(names, nil) {
					if f.Path == path && f.OldPath != nil {
						result.PreviousPath = *f.OldPath
						break
					}
				}
			}
		}
	}
	return result, nil
}
