package gitcli

import (
	"context"
	"fmt"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// RemoteInfo describes a configured Git remote's fetch and push URLs.
type RemoteInfo struct {
	Name    string `json:"name"`
	URL     string `json:"url"`
	PushURL string `json:"push_url"`
}

// ListRemotes returns configured remote names.
func (c *GitClient) ListRemotes(ctx context.Context, repoPath string) ([]string, error) {
	res, err := c.RunRead(ctx, repoPath, "remote")
	if err != nil || res.ExitCode != 0 {
		return nil, ClassifyGitError("remote", res, err)
	}
	remotes := []string{}
	for _, line := range strings.Split(strings.ReplaceAll(string(res.Stdout), "\r\n", "\n"), "\n") {
		name := strings.TrimSpace(line)
		if name != "" {
			remotes = append(remotes, name)
		}
	}
	return remotes, nil
}

// ListRemoteDetails returns each remote with its resolved fetch URL and push URL.
func (c *GitClient) ListRemoteDetails(ctx context.Context, repoPath string) ([]RemoteInfo, error) {
	names, err := c.ListRemotes(ctx, repoPath)
	if err != nil {
		return nil, err
	}
	byName := make(map[string]*RemoteInfo, len(names))
	for _, n := range names {
		byName[n] = &RemoteInfo{Name: n}
	}

	// Parse `git remote -v` first, then apply explicit `remote.<name>.pushurl` overrides.
	vRes, err := c.RunRead(ctx, repoPath, "remote", "-v")
	if err == nil && vRes.ExitCode == 0 {
		for _, line := range strings.Split(strings.ReplaceAll(string(vRes.Stdout), "\r\n", "\n"), "\n") {
			fields := strings.Fields(line)
			if len(fields) < 2 {
				continue
			}
			info, ok := byName[fields[0]]
			if !ok {
				continue
			}
			kind := ""
			if len(fields) >= 3 {
				kind = fields[2]
			}
			switch kind {
			case "(fetch)":
				if info.URL == "" {
					info.URL = fields[1]
				}
			case "(push)":
				info.PushURL = fields[1]
			default:
				if info.URL == "" {
					info.URL = fields[1]
				}
			}
		}
	}

	cfgRes, cfgErr := c.RunRead(ctx, repoPath, "config", "--get-regexp", `^remote\..*\.(url|pushurl)$`)
	if cfgErr == nil && cfgRes.ExitCode == 0 {
		for _, line := range strings.Split(strings.ReplaceAll(string(cfgRes.Stdout), "\r\n", "\n"), "\n") {
			k, v, ok := strings.Cut(strings.TrimSpace(line), " ")
			if !ok || !strings.HasPrefix(k, "remote.") {
				continue
			}
			rest := strings.TrimPrefix(k, "remote.")
			switch {
			case strings.HasSuffix(rest, ".pushurl"):
				name := strings.TrimSuffix(rest, ".pushurl")
				if info, exists := byName[name]; exists {
					info.PushURL = v
				}
			case strings.HasSuffix(rest, ".url"):
				name := strings.TrimSuffix(rest, ".url")
				if info, exists := byName[name]; exists {
					info.URL = v
				}
			}
		}
	}

	out := make([]RemoteInfo, 0, len(names))
	for _, n := range names {
		info := byName[n]
		if info.PushURL == "" {
			info.PushURL = info.URL
		}
		out = append(out, *info)
	}
	return out, nil
}

// AddRemote adds a new remote named name pointing to remoteURL.
func (c *GitClient) AddRemote(ctx context.Context, repoPath, name, remoteURL string) error {
	trimmedName := strings.TrimSpace(name)
	trimmedURL := strings.TrimSpace(remoteURL)
	if trimmedName == "" {
		return domain.NewProtocolError(errcodes.GitRemoteNameEmpty, "remote name cannot be empty")
	}
	if trimmedURL == "" {
		return domain.NewProtocolError(errcodes.GitRemoteURLEmpty, "remote URL cannot be empty")
	}

	existing, err := c.ListRemotes(ctx, repoPath)
	if err == nil {
		for _, r := range existing {
			if r == trimmedName {
				return domain.NewProtocolErrorWith(
					errcodes.GitRemoteDuplicate,
					fmt.Sprintf("remote %q already exists", trimmedName),
					domain.ErrorParam{Key: "name", Value: trimmedName},
				)
			}
		}
	}

	res, err := c.RunWrite(ctx, repoPath, "remote", "add", trimmedName, trimmedURL)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("remote", res, err)
	}
	return nil
}

// SetRemoteURL updates the primary fetch/push URL for remote name.
func (c *GitClient) SetRemoteURL(ctx context.Context, repoPath, name, remoteURL string) error {
	if strings.TrimSpace(name) == "" {
		return domain.NewProtocolError(errcodes.GitRemoteNameEmpty, "remote name cannot be empty")
	}
	if strings.TrimSpace(remoteURL) == "" {
		return domain.NewProtocolError(errcodes.GitRemoteURLEmpty, "remote URL cannot be empty")
	}
	res, err := c.RunWrite(ctx, repoPath, "remote", "set-url", name, strings.TrimSpace(remoteURL))
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("remote", res, err)
	}
	return nil
}

// SetRemotePushURL sets or clears a separate push URL for remote name.
func (c *GitClient) SetRemotePushURL(ctx context.Context, repoPath, name string, pushURL *string) error {
	if strings.TrimSpace(name) == "" {
		return domain.NewProtocolError(errcodes.GitRemoteNameEmpty, "remote name cannot be empty")
	}
	var resErr error
	var args []string
	if pushURL == nil || strings.TrimSpace(*pushURL) == "" {
		args = []string{"remote", "set-url", "--delete", "--push", name, ".*"}
	} else {
		args = []string{"remote", "set-url", "--push", name, strings.TrimSpace(*pushURL)}
	}
	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil || res.ExitCode != 0 {
		// Deleting a non-existent pushurl is a benign no-op.
		if pushURL == nil && strings.Contains(strings.ToLower(string(res.Stderr)), "no such pushurl") {
			return nil
		}
		resErr = ClassifyGitError("remote", res, err)
	}
	return resErr
}

// RenameRemote renames remote oldName to newName.
func (c *GitClient) RenameRemote(ctx context.Context, repoPath, oldName, newName string) error {
	if strings.TrimSpace(oldName) == "" || strings.TrimSpace(newName) == "" {
		return domain.NewProtocolError(errcodes.GitRemoteNameEmpty, "remote name cannot be empty")
	}
	res, err := c.RunWrite(ctx, repoPath, "remote", "rename", oldName, newName)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("remote", res, err)
	}
	return nil
}

// RemoveRemote removes the named remote.
func (c *GitClient) RemoveRemote(ctx context.Context, repoPath, name string) error {
	if strings.TrimSpace(name) == "" {
		return domain.NewProtocolError(errcodes.GitRemoteNameEmpty, "remote name cannot be empty")
	}
	res, err := c.RunWrite(ctx, repoPath, "remote", "remove", name)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("remote", res, err)
	}
	return nil
}
