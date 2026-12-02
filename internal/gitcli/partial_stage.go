package gitcli

import (
	"context"
	"fmt"
	"path/filepath"
	"strings"
)

// SetPatchStaged applies a displayed hunk or changed line to the index.
// line == -1 selects the whole hunk. The source patch retains the exact bytes
// Git produced, including carriage returns and missing final newlines.
func (r *Repository) SetPatchStaged(ctx context.Context, change Change, staged bool, expected FileDiff, hunk, line int) error {
	if r.WorkTree == "" || !validFilePath(change.Path) || change.Path != expected.Path {
		return fmt.Errorf("invalid partial staging path")
	}
	if expected.patchDigest == ([32]byte{}) {
		return fmt.Errorf("select a complete patch before updating the index")
	}
	lock, err := r.lockCheckoutIndex(ctx)
	if err != nil {
		return err
	}
	defer lock.close()
	applied := false
	_, err = r.workingDiff(ctx, change, staged, true, WorkingMove{}, func(git *workingGit, current FileDiff, raw []byte) error {
		if current.patchDigest != expected.patchDigest {
			return fmt.Errorf("the diff changed, refresh and try again")
		}
		selected, err := selectIndexPatch(string(raw), hunk, line, staged)
		if err != nil {
			return err
		}
		git.index = filepath.Join(git.dir, "partial-index")
		git.settings = append(git.settings, "-c", "core.splitIndex=false")
		if err := copyOriginalIndex(lock.root, git.index); err != nil {
			return err
		}
		if _, err := git.run(ctx, selected, 64<<10, "apply", "--cached", "--whitespace=nowarn", "--unidiff-zero", "-"); err != nil {
			return err
		}
		if err := publishIndex(lock.root, lock.file, lock.info, git.index, func() error {
			return r.checkIndexCheckout(ctx)
		}); err != nil {
			return err
		}
		applied = true
		return nil
	})
	if err != nil {
		return err
	}
	if !applied {
		return fmt.Errorf("the diff changed, refresh and try again")
	}
	return nil
}

func selectIndexPatch(patch string, hunk, line int, reverse bool) (string, error) {
	header, rest, found := strings.Cut(patch, "\n@@ ")
	if !found || strings.Count(header, "diff --git ") != 1 ||
		strings.Contains(header, "\n--- /dev/null") || strings.Contains(header, "\n+++ /dev/null") ||
		strings.Contains(header, "\nold mode ") || strings.Contains(header, "\nnew mode ") {
		return "", fmt.Errorf("partial staging requires a modified text file")
	}
	hunks := strings.Split(rest, "\n@@ ")
	if hunk < 0 || hunk >= len(hunks) {
		return "", fmt.Errorf("invalid diff hunk")
	}
	rangeText, body, _ := strings.Cut("@@ "+hunks[hunk], "\n")
	ranges, err := parseHunk(rangeText)
	if err != nil {
		return "", err
	}
	if reverse {
		ranges.OldStart, ranges.OldLines = ranges.NewStart, ranges.NewLines
	}
	var reduced strings.Builder
	index, newCount := 0, 0
	changed := false
	keep := false
	for row := range strings.SplitSeq(strings.TrimSuffix(body, "\n"), "\n") {
		if strings.HasPrefix(row, "\\ ") {
			if keep {
				fmt.Fprintln(&reduced, row)
			}
			continue
		}
		if row == "" {
			return "", fmt.Errorf("invalid diff row")
		}
		prefix := row[0]
		if reverse && prefix != ' ' {
			if prefix == '+' {
				prefix = '-'
			} else {
				prefix = '+'
			}
		}
		keep = line == -1 || line == index || prefix != '+'
		if keep {
			if line != -1 && line != index {
				prefix = ' '
			}
			if prefix != '-' {
				newCount++
			}
			changed = changed || prefix != ' '
			fmt.Fprintf(&reduced, "%c%s\n", prefix, row[1:])
		}
		index++
	}
	if !changed {
		return "", fmt.Errorf("select a changed line or hunk")
	}
	newStart := ranges.OldStart
	if ranges.OldLines == 0 && newCount > 0 {
		newStart++
	} else if ranges.OldLines > 0 && newCount == 0 {
		newStart--
	}
	return fmt.Sprintf("%s\n@@ -%d,%d +%d,%d @@\n%s", header, ranges.OldStart, ranges.OldLines,
		newStart, newCount, reduced.String()), nil
}
