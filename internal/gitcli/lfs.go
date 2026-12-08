package gitcli

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// LfsStatus inspects Git LFS binary availability, repo installation, and `.gitattributes` tracked patterns.
func (c *GitClient) LfsStatus(ctx context.Context, repoPath string) (domain.LfsStatus, error) {
	status := domain.LfsStatus{
		Patterns: []string{},
	}

	verRes, verErr := c.RunRead(ctx, repoPath, "lfs", "version")
	status.Available = verErr == nil && verRes.ExitCode == 0

	cfgRes, cfgErr := c.RunRead(ctx, repoPath, "config", "--local", "--get", "filter.lfs.process")
	if cfgErr == nil && cfgRes.ExitCode == 0 && strings.TrimSpace(string(cfgRes.Stdout)) != "" {
		status.Installed = true
	}

	workdir, err := c.Workdir(ctx, repoPath)
	if err == nil {
		attrPath := filepath.Join(workdir, ".gitattributes")
		if raw, rErr := os.ReadFile(attrPath); rErr == nil {
			status.Patterns = parseLfsAttributePatterns(string(raw))
		} else if !os.IsNotExist(rErr) {
			return status, domain.NewUnknownErrorWith(
				errcodes.GitReadGitattributes,
				fmt.Sprintf("read .gitattributes: %v", rErr),
				domain.ErrorParam{Key: "error", Value: rErr.Error()},
			).WithCause(rErr)
		}
	}
	return status, nil
}

func parseLfsAttributePatterns(content string) []string {
	patterns := []string{}
	for _, line := range strings.Split(strings.ReplaceAll(content, "\r\n", "\n"), "\n") {
		trimmed := strings.TrimSpace(line)
		if trimmed == "" || strings.HasPrefix(trimmed, "#") {
			continue
		}
		if strings.Contains(trimmed, "filter=lfs") {
			fields := strings.Fields(trimmed)
			if len(fields) > 0 {
				patterns = append(patterns, fields[0])
			}
		}
	}
	return patterns
}

// ValidateLfsPattern validates an LFS tracking pattern against GitWave rules.
func ValidateLfsPattern(pattern string) (string, error) {
	trimmed := strings.TrimSpace(pattern)
	if trimmed == "" {
		return "", domain.NewProtocolError(errcodes.GitLfsInvalidPattern, "invalid LFS pattern")
	}
	if strings.ContainsAny(trimmed, " \t\r\n") {
		return "", domain.NewProtocolError(errcodes.GitLfsPatternSpaces, "LFS patterns cannot contain spaces")
	}
	if strings.HasPrefix(trimmed, "#") {
		return "", domain.NewProtocolError(errcodes.GitLfsPatternComment, "LFS patterns cannot start with #")
	}
	return trimmed, nil
}

// LfsInstall installs Git LFS filters locally (`git lfs install --local`).
func (c *GitClient) LfsInstall(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "lfs", "install", "--local")
	if err != nil {
		return domain.NewProtocolErrorWith(
			errcodes.GitLfsCLIFailed,
			err.Error(),
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	if res.ExitCode != 0 {
		return domain.NewProtocolErrorWith(
			errcodes.GitLfsInstallFailed,
			strings.TrimSpace(string(res.Stderr)),
			domain.ErrorParam{Key: "stderr", Value: strings.TrimSpace(string(res.Stderr))},
		)
	}
	return nil
}

// LfsTrack adds an LFS tracking pattern (`git lfs track -- <pattern>`).
func (c *GitClient) LfsTrack(ctx context.Context, repoPath, pattern string) error {
	clean, err := ValidateLfsPattern(pattern)
	if err != nil {
		return err
	}
	res, runErr := c.RunWrite(ctx, repoPath, "lfs", "track", "--", clean)
	if runErr != nil || res.ExitCode != 0 {
		msg := strings.TrimSpace(string(res.Stderr))
		if runErr != nil {
			msg = runErr.Error()
		}
		return domain.NewProtocolErrorWith(
			errcodes.GitLfsCLIFailed,
			msg,
			domain.ErrorParam{Key: "error", Value: msg},
		)
	}
	return nil
}

// LfsUntrack removes an LFS tracking pattern (`git lfs untrack -- <pattern>`).
func (c *GitClient) LfsUntrack(ctx context.Context, repoPath, pattern string) error {
	clean, err := ValidateLfsPattern(pattern)
	if err != nil {
		return err
	}
	res, runErr := c.RunWrite(ctx, repoPath, "lfs", "untrack", "--", clean)
	if runErr != nil || res.ExitCode != 0 {
		msg := strings.TrimSpace(string(res.Stderr))
		if runErr != nil {
			msg = runErr.Error()
		}
		return domain.NewProtocolErrorWith(
			errcodes.GitLfsCLIFailed,
			msg,
			domain.ErrorParam{Key: "error", Value: msg},
		)
	}
	return nil
}
