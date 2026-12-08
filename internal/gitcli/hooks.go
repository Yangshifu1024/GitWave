package gitcli

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// KnownHookNames lists the standard client-side Git hooks exposed in GitWave's Hooks panel.
var KnownHookNames = []string{
	"applypatch-msg",
	"pre-applypatch",
	"post-applypatch",
	"pre-commit",
	"pre-merge-commit",
	"prepare-commit-msg",
	"commit-msg",
	"post-commit",
	"pre-rebase",
	"post-checkout",
	"post-merge",
	"pre-push",
	"post-rewrite",
}

func validateHookName(name string) error {
	if !slices.Contains(KnownHookNames, name) {
		return domain.NewProtocolErrorWith(
			errcodes.GitHookInvalidName,
			fmt.Sprintf("invalid hook name: %s", name),
			domain.ErrorParam{Key: "name", Value: name},
		)
	}
	return nil
}

func (c *GitClient) resolveHooksDir(ctx context.Context, repoPath string) (string, error) {
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "--path-format=absolute", "--git-path", "hooks")
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("rev-parse", res, err)
	}
	dir := strings.TrimSpace(string(res.Stdout))
	if !filepath.IsAbs(dir) {
		dir = filepath.Join(repoPath, dir)
	}
	return filepath.Clean(dir), nil
}

// ListHooks returns metadata for all known Git hooks in the repository's effective hooks directory.
func (c *GitClient) ListHooks(ctx context.Context, repoPath string) ([]domain.HookInfo, error) {
	hooksDir, err := c.resolveHooksDir(ctx, repoPath)
	if err != nil {
		return nil, err
	}

	out := make([]domain.HookInfo, 0, len(KnownHookNames))
	for _, name := range KnownHookNames {
		actual := filepath.Join(hooksDir, name)
		info, statErr := os.Stat(actual)
		exists := statErr == nil && !info.IsDir()
		executable := exists && runtime.GOOS != "windows" && (info.Mode().Perm()&0o111 != 0)
		out = append(out, domain.HookInfo{
			Name:       name,
			ActualPath: actual,
			Exists:     exists,
			Executable: executable,
		})
	}
	return out, nil
}

// ReadHook reads the contents of the named hook script (empty string if absent).
func (c *GitClient) ReadHook(ctx context.Context, repoPath, name string) (string, error) {
	if err := validateHookName(name); err != nil {
		return "", err
	}
	hooksDir, err := c.resolveHooksDir(ctx, repoPath)
	if err != nil {
		return "", err
	}
	target := filepath.Join(hooksDir, name)
	data, readErr := os.ReadFile(target)
	if readErr != nil {
		if os.IsNotExist(readErr) {
			return "", nil
		}
		return "", domain.NewUnknownErrorWith(
			errcodes.GitHookReadFailed,
			fmt.Sprintf("could not read hook: %v", readErr),
			domain.ErrorParam{Key: "error", Value: readErr.Error()},
		).WithCause(readErr)
	}
	return string(data), nil
}

// WriteHook writes a hook script (or deletes it if content is empty) and sets 0755 on Unix.
func (c *GitClient) WriteHook(ctx context.Context, repoPath, name, content string) error {
	if err := validateHookName(name); err != nil {
		return err
	}
	hooksDir, err := c.resolveHooksDir(ctx, repoPath)
	if err != nil {
		return err
	}
	target := filepath.Join(hooksDir, name)
	if content == "" {
		if rmErr := os.Remove(target); rmErr != nil && !os.IsNotExist(rmErr) {
			return domain.NewUnknownErrorWith(
				errcodes.GitHookWriteFailed,
				fmt.Sprintf("could not remove hook: %v", rmErr),
				domain.ErrorParam{Key: "error", Value: rmErr.Error()},
			).WithCause(rmErr)
		}
		return nil
	}

	if mkErr := os.MkdirAll(hooksDir, 0o755); mkErr != nil {
		return domain.NewUnknownErrorWith(
			errcodes.GitHookWriteFailed,
			fmt.Sprintf("could not create hooks dir: %v", mkErr),
			domain.ErrorParam{Key: "error", Value: mkErr.Error()},
		).WithCause(mkErr)
	}
	if writeErr := os.WriteFile(target, []byte(content), 0o755); writeErr != nil {
		return domain.NewUnknownErrorWith(
			errcodes.GitHookWriteFailed,
			fmt.Sprintf("could not write hook: %v", writeErr),
			domain.ErrorParam{Key: "error", Value: writeErr.Error()},
		).WithCause(writeErr)
	}
	if runtime.GOOS != "windows" {
		if chmodErr := os.Chmod(target, 0o755); chmodErr != nil {
			return domain.NewPermissionErrorWith(
				errcodes.GitHookChmodFailed,
				fmt.Sprintf("could not chmod hook: %v", chmodErr),
				domain.ErrorParam{Key: "error", Value: chmodErr.Error()},
			).WithCause(chmodErr)
		}
	}
	return nil
}
