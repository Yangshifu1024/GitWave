package githubpr

import (
	"context"
	"fmt"
	"net/url"
	"strings"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/oscommands"
)

// PRTarget describes the GitHub repository and branches for a pull request.
type PRTarget struct {
	Host       string `json:"host"`
	Owner      string `json:"owner"`
	Repo       string `json:"repo"`
	BaseBranch string `json:"base_branch"`
	HeadBranch string `json:"head_branch"`
}

// ParseRemoteURL extracts (host, owner, repo) from SSH, ssh://, or HTTPS Git remote URLs.
func ParseRemoteURL(remoteURL string) (host, owner, repo string, ok bool) {
	raw := strings.TrimSpace(remoteURL)
	if raw == "" {
		return "", "", "", false
	}

	// SCP-like syntax: git@github.com:owner/repo.git
	if !strings.Contains(raw, "://") && strings.Contains(raw, ":") {
		left, path, found := strings.Cut(raw, ":")
		if found {
			if _, h, hasAt := strings.Cut(left, "@"); hasAt {
				host = h
			} else {
				host = left
			}
			owner, repo, ok = splitOwnerRepo(path)
			return host, owner, repo, ok && host != ""
		}
	}

	u, err := url.Parse(raw)
	if err != nil || u.Hostname() == "" {
		return "", "", "", false
	}
	owner, repo, ok = splitOwnerRepo(strings.TrimPrefix(u.Path, "/"))
	return u.Hostname(), owner, repo, ok
}

func splitOwnerRepo(path string) (owner, repo string, ok bool) {
	cleaned := strings.Trim(path, "/")
	cleaned = strings.TrimSuffix(cleaned, ".git")
	parts := strings.Split(cleaned, "/")
	if len(parts) < 2 || parts[0] == "" || parts[1] == "" {
		return "", "", false
	}
	return parts[0], parts[1], true
}

// CompareURL builds a pre-filled GitHub compare/new-PR URL as fallback when `gh` is unavailable.
func CompareURL(target PRTarget, title, body string) string {
	host := target.Host
	if host == "" {
		host = "github.com"
	}
	baseURL := fmt.Sprintf(
		"https://%s/%s/%s/compare/%s...%s",
		host,
		url.PathEscape(target.Owner),
		url.PathEscape(target.Repo),
		url.PathEscape(target.BaseBranch),
		url.PathEscape(target.HeadBranch),
	)
	q := url.Values{}
	q.Set("expand", "1")
	if strings.TrimSpace(title) != "" {
		q.Set("title", title)
	}
	if strings.TrimSpace(body) != "" {
		q.Set("body", body)
	}
	return baseURL + "?" + q.Encode()
}

// CreatePRWithGH invokes the `gh pr create` CLI and returns the created PR URL.
func CreatePRWithGH(
	ctx context.Context,
	runner oscommands.CmdRunner,
	repoPath, base, head, title, body string,
	draft bool,
) (string, error) {
	if runner == nil {
		runner = oscommands.NewExecRunner()
	}
	args := []string{"pr", "create", "--base", base, "--head", head, "--title", title, "--body", body}
	if draft {
		args = append(args, "--draft")
	}
	res, err := runner.Run(ctx, oscommands.CmdSpec{
		Dir:     repoPath,
		Program: "gh",
		Args:    args,
		Timeout: 30 * time.Second,
	})
	if err != nil {
		if ctx != nil && ctx.Err() != nil {
			return "", domain.NewNetworkError(errcodes.GitHubTimedOut, err.Error()).WithCause(err)
		}
		return "", domain.NewUnknownErrorWith(
			errcodes.GitHubCLIStart,
			err.Error(),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	if res.ExitCode != 0 {
		msg := strings.TrimSpace(string(res.Stderr))
		if msg == "" {
			msg = strings.TrimSpace(string(res.Stdout))
		}
		return "", domain.NewProtocolErrorWith(
			errcodes.GitHubCLIError,
			msg,
			domain.ErrorParam{Key: "error", Value: msg},
		)
	}
	return strings.TrimSpace(string(res.Stdout)), nil
}
