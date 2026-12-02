package gitcli

import (
	"context"
	"fmt"
	"reflect"
	"strings"
)

// SetPatchStaged applies a displayed hunk or changed line to the index.
// line == -1 selects the whole hunk. The source patch retains the exact bytes
// Git produced, including carriage returns and missing final newlines.
func (r *Repository) SetPatchStaged(ctx context.Context, change Change, staged bool, expected FileDiff, hunk, line int) error {
	if r.WorkTree == "" || !validFilePath(change.Path) || change.Path != expected.Path {
		return fmt.Errorf("invalid partial staging path")
	}
	release, err := lockIndexWriter(ctx, r.CommonDir)
	if err != nil {
		return err
	}
	defer release()
	args := []string{"-c", "diff.suppressBlankEmpty=false", "diff", "--no-ext-diff", "--no-textconv",
		"--no-color", "--no-renames", "--src-prefix=a/", "--dst-prefix=b/", "--unified=3"}
	if staged {
		args = append(args, "--cached")
	}
	raw, err := r.readLimited(ctx, "", expandedBytes, append(args, "--", ":(literal)"+change.Path, ":(exclude,literal)"+change.Path+"/")...)
	if err != nil {
		return err
	}
	patch := string(raw)
	var parsed FileDiff
	truncated, err := parsePatch(&parsed, patch, expandedBytes, 100_000, expandedBytes)
	if err != nil || truncated || !reflect.DeepEqual(parsed.Hunks, expected.Hunks) {
		return fmt.Errorf("the diff changed, refresh and try again")
	}
	selected, err := selectIndexPatch(patch, hunk, line, staged)
	if err != nil {
		return err
	}
	_, err = r.readLimited(ctx, selected, 64<<10, "apply", "--cached", "--whitespace=nowarn", "--recount", "--unidiff-zero", "-")
	return err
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
		ranges.OldStart, ranges.NewStart = ranges.NewStart, ranges.OldStart
		ranges.OldLines, ranges.NewLines = ranges.NewLines, ranges.OldLines
	}
	var reduced strings.Builder
	index := 0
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
			fmt.Fprintf(&reduced, "%c%s\n", prefix, row[1:])
		}
		index++
	}
	return fmt.Sprintf("%s\n@@ -%d,%d +%d,%d @@\n%s", header, ranges.OldStart, ranges.OldLines,
		ranges.NewStart, ranges.NewLines, reduced.String()), nil
}
