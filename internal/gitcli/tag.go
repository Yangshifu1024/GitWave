package gitcli

import (
	"bytes"
	"context"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// TagInfo summarizes a lightweight or annotated Git tag.
type TagInfo struct {
	Name        string `json:"name"`
	TargetSHA   string `json:"target_sha"`
	Message     string `json:"message"`
	Tagger      string `json:"tagger"`
	Time        int64  `json:"time"`
	IsAnnotated bool   `json:"is_annotated"`
}

// ListTags returns all tags sorted by creator date descending.
func (c *GitClient) ListTags(ctx context.Context, repoPath string) ([]TagInfo, error) {
	format := "%(refname:short)%00%(objecttype)%00%(objectname)%00%(*objectname)%00%(creatordate:unix)%00%(taggername)%00%(subject)%01"
	res, err := c.RunRead(ctx, repoPath, "for-each-ref", "--sort=-creatordate", "--format="+format, "refs/tags")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("for-each-ref", res, err)
	}

	tags := []TagInfo{}
	for _, rec := range bytes.Split(res.Stdout, []byte{1}) {
		rec = bytes.TrimLeft(rec, "\r\n")
		if len(rec) == 0 {
			continue
		}
		fields := strings.Split(string(rec), "\x00")
		if len(fields) < 7 {
			continue
		}
		isAnnotated := fields[1] == "tag"
		target := fields[3]
		if target == "" {
			target = fields[2]
		}
		ts, _ := strconv.ParseInt(strings.TrimSpace(fields[4]), 10, 64)
		tags = append(tags, TagInfo{
			Name:        fields[0],
			TargetSHA:   target,
			Message:     fields[6],
			Tagger:      fields[5],
			Time:        ts,
			IsAnnotated: isAnnotated,
		})
	}
	return tags, nil
}

// CreateTag creates a lightweight or annotated tag at target (or HEAD when target is empty).
func (c *GitClient) CreateTag(ctx context.Context, repoPath, name, target, message string, annotated bool) error {
	if strings.TrimSpace(name) == "" {
		return domain.NewProtocolError(errcodes.GitTagNameEmpty, "tag name cannot be empty")
	}
	args := []string{"tag"}
	if annotated {
		args = append(args, "-a", "-m", message)
	}
	args = append(args, name)
	if target != "" {
		args = append(args, target)
	}
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("tag", res, err)
	}
	return nil
}

// DeleteTag deletes a local tag.
func (c *GitClient) DeleteTag(ctx context.Context, repoPath, name string) error {
	if strings.TrimSpace(name) == "" {
		return domain.NewProtocolError(errcodes.GitTagNameEmpty, "tag name cannot be empty")
	}
	res, err := c.RunWrite(ctx, repoPath, "tag", "-d", name)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("tag", res, err)
	}
	return nil
}
