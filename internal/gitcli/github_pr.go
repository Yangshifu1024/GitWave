package gitcli

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/url"
	"os"
	"os/exec"
	"strings"
	"time"

	"gitwave.work/internal/process"
)

type PullRequestTarget struct {
	Repository, Head, SHA, Base string
}

func (r *Repository) PullRequestTarget(ctx context.Context) (PullRequestTarget, error) {
	remote, err := r.readLimited(ctx, "", 16<<10, "remote", "get-url", "origin")
	if err != nil {
		return PullRequestTarget{}, fmt.Errorf("an origin remote is required")
	}
	slug := githubSlug(strings.TrimSpace(string(remote)))
	if slug == "" {
		return PullRequestTarget{}, fmt.Errorf("a github.com origin remote is required")
	}
	head, err := r.readLimited(ctx, "", 16<<10, "symbolic-ref", "HEAD")
	if err != nil {
		return PullRequestTarget{}, fmt.Errorf("check out a branch before creating a pull request")
	}
	name, ok := strings.CutPrefix(strings.TrimSpace(string(head)), "refs/heads/")
	if !ok || name == "" {
		return PullRequestTarget{}, fmt.Errorf("check out a branch before creating a pull request")
	}
	sha, err := r.ResolveCommit(ctx, "HEAD")
	if err != nil {
		return PullRequestTarget{}, err
	}
	base := "main"
	if remoteHead, err := r.readLimited(ctx, "", 16<<10, "symbolic-ref", "refs/remotes/origin/HEAD"); err == nil {
		base = strings.TrimPrefix(strings.TrimSpace(string(remoteHead)), "refs/remotes/origin/")
	} else if ref, _, err := r.aiPRBase(ctx, ""); err == nil {
		base = strings.TrimPrefix(strings.TrimPrefix(ref, "refs/remotes/origin/"), "refs/heads/")
	}
	return PullRequestTarget{Repository: slug, Head: name, SHA: sha, Base: base}, nil
}

func githubSlug(remote string) string {
	for _, prefix := range []string{"https://github.com/", "git@github.com:", "ssh://git@github.com/"} {
		path, ok := strings.CutPrefix(remote, prefix)
		if !ok {
			continue
		}
		path = strings.TrimSuffix(strings.TrimRight(path, "/"), ".git")
		parts := strings.Split(path, "/")
		if len(parts) != 2 {
			return ""
		}
		for _, part := range parts {
			if part == "" || part == "." || part == ".." || strings.ContainsFunc(part, func(r rune) bool {
				return !(r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == '.' || r == '-' || r == '_')
			}) {
				return ""
			}
		}
		return path
	}
	return ""
}

func (r *Repository) CreatePullRequest(ctx context.Context, expected PullRequestTarget, base, title, body string) (string, error) {
	current, err := r.PullRequestTarget(ctx)
	if err != nil {
		return "", err
	}
	if current != expected {
		return "", fmt.Errorf("the repository or branch changed, review the target again")
	}
	if base == current.Head || strings.TrimSpace(title) == "" || len(title) > 1024 || len(body) > 262144 {
		return "", fmt.Errorf("check the title, description and base branch")
	}
	if _, err := r.readLimited(ctx, "", 16<<10, "check-ref-format", "refs/heads/"+base); err != nil {
		return "", fmt.Errorf("invalid base branch")
	}
	path := (&url.URL{Path: "repos/" + current.Repository + "/git/ref/heads/" + current.Head}).EscapedPath()
	var head struct{ Object struct{ SHA string } }
	if err := githubAPI(ctx, path, nil, &head); err != nil {
		return "", err
	}
	if head.Object.SHA != current.SHA {
		return "", fmt.Errorf("push the reviewed branch to origin before creating its pull request")
	}
	payload, err := json.Marshal(map[string]string{"head": current.Head, "base": base, "title": title, "body": body})
	if err != nil {
		return "", err
	}
	var result struct{ Number uint64 }
	if err := githubAPI(ctx, "repos/"+current.Repository+"/pulls", payload, &result); err != nil {
		return "", err
	}
	if result.Number == 0 {
		return "", fmt.Errorf("unexpected GitHub response, check open pull requests")
	}
	return fmt.Sprintf("https://github.com/%s/pull/%d", current.Repository, result.Number), nil
}

func githubAPI(parent context.Context, endpoint string, body []byte, target any) error {
	ctx, cancel := context.WithTimeout(parent, 45*time.Second)
	defer cancel()
	args := []string{"api", "--hostname", "github.com", endpoint}
	if body != nil {
		args = append(args, "--method", "POST", "--input", "-")
	}
	cmd := exec.CommandContext(ctx, "gh", args...)
	cmd.Stdin = bytes.NewReader(body)
	cmd.Env = append(os.Environ(), "GH_PROMPT_DISABLED=1", "GH_DEBUG=")
	cmd.WaitDelay = 2 * time.Second
	process.Hide(cmd)
	data, err := gitOutput(cmd, 1<<20)
	if err != nil {
		if ctx.Err() != nil {
			return fmt.Errorf("GitHub CLI request stopped, check open pull requests before retrying: %w", ctx.Err())
		}
		return fmt.Errorf("GitHub CLI: %w", err)
	}
	return json.Unmarshal(data, target)
}
