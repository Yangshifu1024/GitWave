package patch

import (
	"crypto/sha1"
	"encoding/hex"
	"fmt"
	"path/filepath"
	"strconv"
	"strings"
	"unicode/utf8"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// MaxPartialPatchBytes caps partial staging patch previews at 2 MiB (matching Rust partial.rs).
const MaxPartialPatchBytes = 2 * 1024 * 1024

// Preview represents a partial-staging hunk preview and its snapshot guard token.
type Preview struct {
	Token string     `json:"token"`
	Hunks [][]string `json:"hunks"`
}

// Selection identifies one hunk and the 1-based line indices inside that hunk to apply.
type Selection struct {
	Token string `json:"token"`
	Hunk  int    `json:"hunk"`
	Lines []int  `json:"lines"`
}

// AllHunkLineIndices returns every 1-based '+' and '-' line index inside hunk.
func AllHunkLineIndices(hunk []string) []int {
	var out []int
	for i := 1; i < len(hunk); i++ {
		if len(hunk[i]) > 0 && (hunk[i][0] == '+' || hunk[i][0] == '-') {
			out = append(out, i)
		}
	}
	return out
}

// Snapshot holds the parsed patch header and hunks for rebuilding a partial patch.
type Snapshot struct {
	Header  string
	Preview Preview
}

func invalidPartial() error {
	return domain.NewProtocolError(
		errcodes.GitPartialUnavailable,
		"Refresh the file. Partial staging requires a current, regular text-file modification.",
	)
}

// ParsePartialSnapshot validates a single-file unified diff patch and builds a Snapshot + token.
func ParsePartialSnapshot(repoGitDir string, staged bool, targetPath string, rawPatch []byte) (*Snapshot, error) {
	if targetPath == "" || strings.ContainsRune(targetPath, '\x00') {
		return nil, invalidPartial()
	}
	if len(rawPatch) == 0 || len(rawPatch) > MaxPartialPatchBytes || !utf8.Valid(rawPatch) {
		return nil, invalidPartial()
	}

	text := string(rawPatch)
	lines := splitInclusiveNewline(text)

	var header strings.Builder
	var hunks [][]string
	diffHeaders := 0
	sawRegularMode := false
	sawOldPath := false
	sawNewPath := false

	for _, line := range lines {
		if strings.HasPrefix(line, "@@ ") {
			hunks = append(hunks, []string{line})
			continue
		}
		if len(hunks) > 0 {
			if strings.HasPrefix(line, `\`) {
				// Conservative guard matching Rust partial.rs on no-newline-at-EOF markers.
				return nil, invalidPartial()
			}
			idx := len(hunks) - 1
			hunks[idx] = append(hunks[idx], line)
			continue
		}

		// Header line validation
		trimmed := strings.TrimRight(line, "\r\n")
		if strings.HasPrefix(trimmed, "diff --git ") {
			diffHeaders++
			if diffHeaders > 1 {
				return nil, invalidPartial()
			}
		}
		for _, forbidden := range []string{
			"new file mode ",
			"deleted file mode ",
			"old mode ",
			"new mode ",
			"rename from ",
			"rename to ",
			"copy from ",
			"copy to ",
			"GIT binary patch",
			"Binary files ",
		} {
			if strings.HasPrefix(trimmed, forbidden) {
				return nil, invalidPartial()
			}
		}
		if strings.HasPrefix(trimmed, "index ") {
			parts := strings.Fields(trimmed)
			if len(parts) < 3 || (parts[2] != "100644" && parts[2] != "100755") {
				return nil, invalidPartial()
			}
			sawRegularMode = true
		}
		oldPrefix, newPrefix := "a/", "b/"
		if staged {
			oldPrefix, newPrefix = "b/", "a/"
		}
		if strings.HasPrefix(trimmed, "--- ") {
			rawPath := unquoteGitPath(strings.TrimPrefix(trimmed, "--- "))
			if !strings.HasPrefix(rawPath, oldPrefix) || strings.TrimPrefix(rawPath, oldPrefix) != targetPath {
				return nil, invalidPartial()
			}
			sawOldPath = true
		}
		if strings.HasPrefix(trimmed, "+++ ") {
			rawPath := unquoteGitPath(strings.TrimPrefix(trimmed, "+++ "))
			if !strings.HasPrefix(rawPath, newPrefix) || strings.TrimPrefix(rawPath, newPrefix) != targetPath {
				return nil, invalidPartial()
			}
			sawNewPath = true
		}
		header.WriteString(line)
	}

	if diffHeaders != 1 || !sawRegularMode || !sawOldPath || !sawNewPath || len(hunks) == 0 {
		return nil, invalidPartial()
	}

	token := PartialToken(repoGitDir, staged, rawPatch)

	return &Snapshot{
		Header: header.String(),
		Preview: Preview{
			Token: token,
			Hunks: hunks,
		},
	}, nil
}

// PartialToken identifies the exact diff bytes that the user reviewed.
func PartialToken(repoGitDir string, staged bool, rawPatch []byte) string {
	return fmt.Sprintf("%s:%t:%s", gitBlobSHA1([]byte(filepath.Clean(repoGitDir))), staged, gitBlobSHA1(rawPatch))
}

// BuildPartialPatch reconstructs a valid unified diff patch containing only the selected lines.
func BuildPartialPatch(snap *Snapshot, selection Selection) (string, error) {
	if snap == nil || snap.Preview.Token != selection.Token {
		return "", invalidPartial()
	}
	if selection.Hunk < 0 || selection.Hunk >= len(snap.Preview.Hunks) {
		return "", invalidPartial()
	}
	hunk := snap.Preview.Hunks[selection.Hunk]
	if len(hunk) < 2 || len(selection.Lines) == 0 {
		return "", invalidPartial()
	}

	selected := make(map[int]struct{}, len(selection.Lines))
	for _, idx := range selection.Lines {
		if idx <= 0 || idx >= len(hunk) {
			return "", invalidPartial()
		}
		line := hunk[idx]
		if len(line) == 0 || (line[0] != '+' && line[0] != '-') {
			return "", invalidPartial()
		}
		selected[idx] = struct{}{}
	}

	oldStart, _, _, _, ok := parseHunkHeader(strings.TrimRight(hunk[0], "\r\n"))
	if !ok {
		return "", invalidPartial()
	}

	var body strings.Builder
	oldCount := 0
	newCount := 0
	for i := 1; i < len(hunk); i++ {
		line := hunk[i]
		if len(line) == 0 {
			return "", invalidPartial()
		}
		_, isSelected := selected[i]
		switch line[0] {
		case '+':
			if !isSelected {
				continue
			}
			body.WriteString(line)
			newCount++
		case '-':
			if !isSelected {
				body.WriteByte(' ')
				body.WriteString(line[1:])
				oldCount++
				newCount++
			} else {
				body.WriteString(line)
				oldCount++
			}
		case ' ':
			body.WriteString(line)
			oldCount++
			newCount++
		default:
			return "", invalidPartial()
		}
	}

	start := int(oldStart)
	newStart := start
	if oldCount == 0 {
		newStart = start + 1
	} else if newCount == 0 && start > 0 {
		newStart = start - 1
	}

	return fmt.Sprintf("%s@@ -%d,%d +%d,%d @@\n%s",
		snap.Header, start, oldCount, newStart, newCount, body.String()), nil
}

func splitInclusiveNewline(s string) []string {
	var lines []string
	start := 0
	for i := 0; i < len(s); i++ {
		if s[i] == '\n' {
			lines = append(lines, s[start:i+1])
			start = i + 1
		}
	}
	if start < len(s) {
		lines = append(lines, s[start:])
	}
	return lines
}

func gitBlobSHA1(data []byte) string {
	h := sha1.New()
	_, _ = h.Write([]byte("blob "))
	_, _ = h.Write([]byte(strconv.Itoa(len(data))))
	_, _ = h.Write([]byte{0})
	_, _ = h.Write(data)
	return hex.EncodeToString(h.Sum(nil))
}
