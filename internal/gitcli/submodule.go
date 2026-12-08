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

// SubmoduleInfo summarizes a repository submodule entry.
type SubmoduleInfo struct {
	Name        string `json:"name"`
	Path        string `json:"path"`
	URL         string `json:"url"`
	Branch      string `json:"branch,omitempty"`
	HeadSHA     string `json:"head_sha"`
	Initialized bool   `json:"initialized"`
}

// ListSubmodules returns all submodules declared in `.gitmodules` and their initialization status.
func (c *GitClient) ListSubmodules(ctx context.Context, repoPath string) ([]SubmoduleInfo, error) {
	workdir, err := c.Workdir(ctx, repoPath)
	if err != nil {
		return nil, err
	}
	gitmodulesPath := filepath.Join(workdir, ".gitmodules")
	if _, statErr := os.Stat(gitmodulesPath); os.IsNotExist(statErr) {
		return []SubmoduleInfo{}, nil
	}

	// Read .gitmodules entries via `git config --file .gitmodules --list`
	cfgRes, err := c.RunRead(ctx, repoPath, "config", "--file", gitmodulesPath, "--list")
	if err != nil || cfgRes.ExitCode != 0 {
		return []SubmoduleInfo{}, nil
	}

	byName := make(map[string]*SubmoduleInfo)
	var order []string
	for _, line := range strings.Split(strings.ReplaceAll(string(cfgRes.Stdout), "\r\n", "\n"), "\n") {
		k, v, ok := strings.Cut(line, "=")
		if !ok || !strings.HasPrefix(k, "submodule.") {
			continue
		}
		rest := strings.TrimPrefix(k, "submodule.")
		dot := strings.LastIndexByte(rest, '.')
		if dot <= 0 {
			continue
		}
		name := rest[:dot]
		field := rest[dot+1:]
		entry, exists := byName[name]
		if !exists {
			entry = &SubmoduleInfo{Name: name}
			byName[name] = entry
			order = append(order, name)
		}
		switch field {
		case "path":
			entry.Path = v
		case "url":
			entry.URL = v
		case "branch":
			entry.Branch = v
		}
	}

	// Overlay status from `git submodule status`
	stRes, stErr := c.RunRead(ctx, repoPath, "submodule", "status")
	if stErr == nil && stRes.ExitCode == 0 {
		byPath := make(map[string]*SubmoduleInfo, len(byName))
		for _, entry := range byName {
			byPath[entry.Path] = entry
		}
		for _, line := range strings.Split(strings.ReplaceAll(string(stRes.Stdout), "\r\n", "\n"), "\n") {
			if len(line) < 2 {
				continue
			}
			prefix := line[0]
			fields := strings.Fields(line[1:])
			if len(fields) < 2 {
				continue
			}
			sha := fields[0]
			subPath := fields[1]
			if entry, ok := byPath[subPath]; ok {
				entry.HeadSHA = sha
				entry.Initialized = prefix != '-'
			}
		}
	}

	out := make([]SubmoduleInfo, 0, len(order))
	for _, name := range order {
		out = append(out, *byName[name])
	}
	return out, nil
}

// InitSubmodule initializes the named submodule (`git submodule init -- <path>`).
func (c *GitClient) InitSubmodule(ctx context.Context, repoPath, name string) error {
	sub, err := c.findSubmodule(ctx, repoPath, name)
	if err != nil {
		return err
	}
	res, err := c.RunWrite(ctx, repoPath, "submodule", "init", "--", sub.Path)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("submodule", res, err)
	}
	return nil
}

// UpdateSubmodule updates the named submodule (`git submodule update --init [--recursive] -- <path>`).
func (c *GitClient) UpdateSubmodule(ctx context.Context, repoPath, name string, recursive bool) error {
	sub, err := c.findSubmodule(ctx, repoPath, name)
	if err != nil {
		return err
	}
	args := []string{"submodule", "update", "--init"}
	if recursive {
		args = append(args, "--recursive")
	}
	args = append(args, "--", sub.Path)
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("submodule", res, err)
	}
	return nil
}

// AddSubmodule adds a submodule at relPath pointing to remoteURL.
func (c *GitClient) AddSubmodule(ctx context.Context, repoPath, remoteURL, relPath, branch string) error {
	if strings.TrimSpace(remoteURL) == "" || strings.TrimSpace(relPath) == "" {
		return domain.NewProtocolError(errcodes.GitSubmoduleArgsRequired, "submodule URL and path are both required")
	}
	if err := RejectEscapingSyntax(relPath); err != nil {
		return domain.NewProtocolError(errcodes.GitSubmodulePathInvalid, "submodule path must be relative inside the repository").WithCause(err)
	}
	args := []string{"submodule", "add"}
	if strings.TrimSpace(branch) != "" {
		args = append(args, "-b", strings.TrimSpace(branch))
	}
	args = append(args, strings.TrimSpace(remoteURL), relPath)
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return domain.NewProtocolErrorWith(
			errcodes.GitSubmoduleAddFailed,
			strings.TrimSpace(string(res.Stderr)),
			domain.ErrorParam{Key: "error", Value: strings.TrimSpace(string(res.Stderr))},
		)
	}
	return nil
}

// DeinitSubmodule deinitializes the named submodule (`git submodule deinit [-f] -- <path>`).
func (c *GitClient) DeinitSubmodule(ctx context.Context, repoPath, name string, force bool) error {
	sub, err := c.findSubmodule(ctx, repoPath, name)
	if err != nil {
		return err
	}
	args := []string{"submodule", "deinit"}
	if force {
		args = append(args, "-f")
	}
	args = append(args, "--", sub.Path)
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("submodule", res, err)
	}
	return nil
}

func (c *GitClient) findSubmodule(ctx context.Context, repoPath, name string) (SubmoduleInfo, error) {
	list, err := c.ListSubmodules(ctx, repoPath)
	if err != nil {
		return SubmoduleInfo{}, err
	}
	for _, s := range list {
		if s.Name == name || s.Path == name {
			return s, nil
		}
	}
	return SubmoduleInfo{}, domain.NewProtocolErrorWith(
		errcodes.GitSubmoduleNotFound,
		fmt.Sprintf("submodule not found: %s", name),
		domain.ErrorParam{Key: "name", Value: name},
	)
}
