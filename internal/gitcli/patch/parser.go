package patch

import (
	"bytes"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

// ParseUnifiedDiff parses `git diff --no-ext-diff --no-color` output into FileDiff structs.
func ParseUnifiedDiff(raw []byte) ([]domain.FileDiff, error) {
	if len(bytes.TrimSpace(raw)) == 0 {
		return []domain.FileDiff{}, nil
	}

	lines := splitLinesStripCRLF(string(raw))
	var files []domain.FileDiff
	var cur *domain.FileDiff
	var curHunk *domain.DiffHunk
	var oldLineNo uint32
	var newLineNo uint32
	inHunk := false

	flushHunk := func() {
		if cur != nil && curHunk != nil {
			if curHunk.Lines == nil {
				curHunk.Lines = []domain.DiffLine{}
			}
			cur.Hunks = append(cur.Hunks, *curHunk)
			curHunk = nil
		}
		inHunk = false
	}

	flushFile := func() {
		flushHunk()
		if cur != nil {
			if cur.Hunks == nil {
				cur.Hunks = []domain.DiffHunk{}
			}
			files = append(files, *cur)
			cur = nil
		}
	}

	for _, line := range lines {
		if strings.HasPrefix(line, "diff --git ") {
			flushFile()
			oldPath, newPath := parseDiffGitHeader(line)
			p := newPath
			if p == "" {
				p = oldPath
			}
			cur = &domain.FileDiff{
				Path:  p,
				Hunks: []domain.DiffHunk{},
			}
			continue
		}
		if cur == nil {
			continue
		}

		if strings.HasPrefix(line, "@@ ") {
			flushHunk()
			os, ol, ns, nl, ok := parseHunkHeader(line)
			if !ok {
				continue
			}
			curHunk = &domain.DiffHunk{
				OldStart: os,
				OldLines: ol,
				NewStart: ns,
				NewLines: nl,
				Lines:    []domain.DiffLine{},
			}
			oldLineNo = os
			newLineNo = ns
			inHunk = true
			continue
		}

		if inHunk && curHunk != nil {
			if strings.HasPrefix(line, `\`) {
				// "\ No newline at end of file" — keep line numbers unaffected.
				continue
			}
			if line == "" {
				// Empty context line when git omits leading space (defensive).
				o := oldLineNo
				n := newLineNo
				curHunk.Lines = append(curHunk.Lines, domain.DiffLine{
					Kind:      domain.DiffLineContext,
					Content:   "",
					OldLineNo: &o,
					NewLineNo: &n,
				})
				oldLineNo++
				newLineNo++
				continue
			}
			switch line[0] {
			case '+':
				n := newLineNo
				curHunk.Lines = append(curHunk.Lines, domain.DiffLine{
					Kind:      domain.DiffLineAdded,
					Content:   line[1:],
					OldLineNo: nil,
					NewLineNo: &n,
				})
				newLineNo++
				cur.Additions++
			case '-':
				o := oldLineNo
				curHunk.Lines = append(curHunk.Lines, domain.DiffLine{
					Kind:      domain.DiffLineRemoved,
					Content:   line[1:],
					OldLineNo: &o,
					NewLineNo: nil,
				})
				oldLineNo++
				cur.Deletions++
			case ' ':
				o := oldLineNo
				n := newLineNo
				curHunk.Lines = append(curHunk.Lines, domain.DiffLine{
					Kind:      domain.DiffLineContext,
					Content:   line[1:],
					OldLineNo: &o,
					NewLineNo: &n,
				})
				oldLineNo++
				newLineNo++
			}
			continue
		}

		// File header metadata lines (before first @@)
		switch {
		case strings.HasPrefix(line, "index "):
			oldSHA, newSHA := parseIndexLine(line)
			cur.OldSHA = oldSHA
			cur.NewSHA = newSHA
		case strings.HasPrefix(line, "rename to "):
			cur.Path = unquoteGitPath(strings.TrimPrefix(line, "rename to "))
		case strings.HasPrefix(line, "copy to "):
			cur.Path = unquoteGitPath(strings.TrimPrefix(line, "copy to "))
		case strings.HasPrefix(line, "--- "):
			p := strings.TrimPrefix(line, "--- ")
			if p != "/dev/null" {
				p = trimGitDiffPrefix(unquoteGitPath(p), "a/")
				if cur.Path == "" {
					cur.Path = p
				}
			}
		case strings.HasPrefix(line, "+++ "):
			p := strings.TrimPrefix(line, "+++ ")
			if p != "/dev/null" {
				cur.Path = trimGitDiffPrefix(unquoteGitPath(p), "b/")
			}
		}
	}

	flushFile()
	if files == nil {
		return []domain.FileDiff{}, nil
	}
	return files, nil
}

func splitLinesStripCRLF(s string) []string {
	if s == "" {
		return nil
	}
	s = strings.TrimSuffix(s, "\n")
	rawLines := strings.Split(s, "\n")
	for i := range rawLines {
		rawLines[i] = strings.TrimSuffix(rawLines[i], "\r")
	}
	return rawLines
}

func parseDiffGitHeader(line string) (oldPath, newPath string) {
	rest := strings.TrimPrefix(line, "diff --git ")
	// Handle standard "a/<p> b/<p>" split.
	if idx := strings.Index(rest, " b/"); idx >= 0 {
		left := trimGitDiffPrefix(unquoteGitPath(rest[:idx]), "a/")
		right := trimGitDiffPrefix(unquoteGitPath(rest[idx+1:]), "b/")
		return left, right
	}
	return "", ""
}

func trimGitDiffPrefix(p, prefix string) string {
	return strings.TrimPrefix(p, prefix)
}

func unquoteGitPath(p string) string {
	if len(p) >= 2 && p[0] == '"' && p[len(p)-1] == '"' {
		if unquoted, err := strconv.Unquote(p); err == nil {
			return unquoted
		}
	}
	return p
}

func parseIndexLine(line string) (oldSHA, newSHA *string) {
	// Format: "index <old>..<new>[ <mode>]"
	rest := strings.TrimPrefix(line, "index ")
	shas, _, _ := strings.Cut(rest, " ")
	oldStr, newStr, ok := strings.Cut(shas, "..")
	if !ok {
		return nil, nil
	}
	if !isZeroOID(oldStr) {
		v := oldStr
		oldSHA = &v
	}
	if !isZeroOID(newStr) {
		v := newStr
		newSHA = &v
	}
	return oldSHA, newSHA
}

func isZeroOID(s string) bool {
	if s == "" {
		return true
	}
	for i := 0; i < len(s); i++ {
		if s[i] != '0' {
			return false
		}
	}
	return true
}

// ParseHunkHeader parses `@@ -oldStart[,oldLines] +newStart[,newLines] @@...`.
func parseHunkHeader(line string) (oldStart, oldLines, newStart, newLines uint32, ok bool) {
	if !strings.HasPrefix(line, "@@ ") {
		return 0, 0, 0, 0, false
	}
	rest := strings.TrimPrefix(line, "@@ ")
	endIdx := strings.Index(rest, " @@")
	if endIdx < 0 {
		return 0, 0, 0, 0, false
	}
	fields := strings.Fields(rest[:endIdx])
	if len(fields) < 2 {
		return 0, 0, 0, 0, false
	}
	os, ol, ok1 := parseRangeSpec(fields[0], '-')
	ns, nl, ok2 := parseRangeSpec(fields[1], '+')
	if !ok1 || !ok2 {
		return 0, 0, 0, 0, false
	}
	return os, ol, ns, nl, true
}

func parseRangeSpec(spec string, prefix byte) (start, count uint32, ok bool) {
	if len(spec) < 2 || spec[0] != prefix {
		return 0, 0, false
	}
	body := spec[1:]
	if sStr, cStr, hasComma := strings.Cut(body, ","); hasComma {
		s, err1 := strconv.ParseUint(sStr, 10, 32)
		c, err2 := strconv.ParseUint(cStr, 10, 32)
		if err1 != nil || err2 != nil {
			return 0, 0, false
		}
		return uint32(s), uint32(c), true
	}
	s, err := strconv.ParseUint(body, 10, 32)
	if err != nil {
		return 0, 0, false
	}
	return uint32(s), 1, true
}
