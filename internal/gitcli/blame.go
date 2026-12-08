package gitcli

import (
	"context"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

// BlameFile returns line-by-line blame annotations for relPath via `git blame --line-porcelain`.
func (c *GitClient) BlameFile(ctx context.Context, repoPath, relPath string) ([]domain.BlameLine, error) {
	if err := RejectEscapingSyntax(relPath); err != nil {
		return nil, err
	}
	res, err := c.RunRead(ctx, repoPath, "blame", "--line-porcelain", "--", relPath)
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("blame", res, err)
	}

	type commitMeta struct {
		author string
		email  string
		time   int64
	}
	cache := make(map[string]commitMeta)

	rawLines := strings.Split(strings.TrimSuffix(string(res.Stdout), "\n"), "\n")
	out := make([]domain.BlameLine, 0)

	var (
		curSHA    string
		curLineNo uint32
		curMeta   commitMeta
	)

	for _, line := range rawLines {
		if line == "" {
			continue
		}
		if line[0] == '\t' {
			out = append(out, domain.BlameLine{
				LineNo:      curLineNo,
				SHA:         curSHA,
				Author:      curMeta.author,
				AuthorEmail: curMeta.email,
				Time:        curMeta.time,
				Content:     strings.TrimSuffix(line[1:], "\r"),
			})
			cache[curSHA] = curMeta
			continue
		}

		// Check header line: "<40-hex-sha> <orig_line> <final_line> [<num_lines>]"
		fields := strings.Fields(line)
		if len(fields) >= 3 && len(fields[0]) >= 40 && isHexString(fields[0]) {
			curSHA = fields[0]
			if ln, pErr := strconv.ParseUint(fields[2], 10, 32); pErr == nil {
				curLineNo = uint32(ln)
			}
			if cached, ok := cache[curSHA]; ok {
				curMeta = cached
			} else {
				curMeta = commitMeta{}
			}
			continue
		}

		switch {
		case strings.HasPrefix(line, "author "):
			curMeta.author = strings.TrimPrefix(line, "author ")
		case strings.HasPrefix(line, "author-mail "):
			mail := strings.TrimPrefix(line, "author-mail ")
			mail = strings.TrimPrefix(mail, "<")
			mail = strings.TrimSuffix(mail, ">")
			curMeta.email = mail
		case strings.HasPrefix(line, "author-time "):
			if t, pErr := strconv.ParseInt(strings.TrimPrefix(line, "author-time "), 10, 64); pErr == nil {
				curMeta.time = t
			}
		}
	}

	return out, nil
}

func isHexString(s string) bool {
	for i := 0; i < len(s); i++ {
		c := s[i]
		if !((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F')) {
			return false
		}
	}
	return true
}
