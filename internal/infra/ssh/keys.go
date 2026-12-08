package ssh

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/oscommands"
)

// SSHKeyInfo summarizes a discovered public key or loaded ssh-agent identity.
type SSHKeyInfo struct {
	Fingerprint string `json:"fingerprint"`
	Comment     string `json:"comment"`
	Type        string `json:"type"`
	Path        string `json:"path"`
	Loaded      bool   `json:"loaded"`
}

// Manager manages ssh-agent identities and SSH host connectivity checks.
type Manager struct {
	runner oscommands.CmdRunner
}

// NewManager creates an SSH Manager using runner (defaults to ExecRunner).
func NewManager(runner oscommands.CmdRunner) *Manager {
	if runner == nil {
		runner = oscommands.NewExecRunner()
	}
	return &Manager{runner: runner}
}

// ListKeys lists loaded keys via `ssh-add -l` and scans `~/.ssh/*.pub`.
func (m *Manager) ListKeys(ctx context.Context) ([]SSHKeyInfo, error) {
	loadedByComment := make(map[string]SSHKeyInfo)
	res, err := m.runner.Run(ctx, oscommands.CmdSpec{
		Program: "ssh-add",
		Args:    []string{"-l"},
		Timeout: 10 * time.Second,
	})
	if err == nil && res.ExitCode == 0 {
		for _, line := range strings.Split(strings.ReplaceAll(string(res.Stdout), "\r\n", "\n"), "\n") {
			fields := strings.Fields(line)
			if len(fields) < 3 {
				continue
			}
			fp := fields[1]
			keyType := strings.Trim(fields[len(fields)-1], "()")
			comment := strings.Join(fields[2:len(fields)-1], " ")
			info := SSHKeyInfo{
				Fingerprint: fp,
				Comment:     comment,
				Type:        keyType,
				Loaded:      true,
			}
			loadedByComment[fp] = info
			if comment != "" {
				loadedByComment[comment] = info
			}
		}
	}

	var out []SSHKeyInfo
	seen := make(map[string]bool)

	if home, hErr := os.UserHomeDir(); hErr == nil && home != "" {
		sshDir := filepath.Join(home, ".ssh")
		entries, rErr := os.ReadDir(sshDir)
		if rErr == nil {
			for _, e := range entries {
				if e.IsDir() || !strings.HasSuffix(e.Name(), ".pub") {
					continue
				}
				pubPath := filepath.Join(sshDir, e.Name())
				privPath := strings.TrimSuffix(pubPath, ".pub")
				raw, readErr := os.ReadFile(pubPath)
				if readErr != nil {
					continue
				}
				fields := strings.Fields(strings.TrimSpace(string(raw)))
				keyType := ""
				comment := e.Name()
				if len(fields) >= 1 {
					keyType = fields[0]
				}
				if len(fields) >= 3 {
					comment = strings.Join(fields[2:], " ")
				}
				_, loaded := loadedByComment[privPath]
				if !loaded {
					_, loaded = loadedByComment[comment]
				}
				info := SSHKeyInfo{
					Comment: comment,
					Type:    keyType,
					Path:    privPath,
					Loaded:  loaded,
				}
				if loadedInfo, ok := loadedByComment[privPath]; ok {
					info.Fingerprint = loadedInfo.Fingerprint
				} else if loadedInfo, ok := loadedByComment[comment]; ok {
					info.Fingerprint = loadedInfo.Fingerprint
				}
				out = append(out, info)
				seen[privPath] = true
			}
		}
	}

	for _, info := range loadedByComment {
		if info.Fingerprint == "" || seen[info.Fingerprint] {
			continue
		}
		seen[info.Fingerprint] = true
		alreadyListed := false
		for _, item := range out {
			if item.Fingerprint == info.Fingerprint && info.Fingerprint != "" {
				alreadyListed = true
				break
			}
		}
		if !alreadyListed {
			out = append(out, info)
		}
	}

	if out == nil {
		return []SSHKeyInfo{}, nil
	}
	return out, nil
}

// AddKey loads a private key into ssh-agent (`ssh-add <path>`).
func (m *Manager) AddKey(ctx context.Context, path string) error {
	expanded := expandHome(strings.TrimSpace(path))
	if expanded == "" {
		return domain.NewProtocolError(errcodes.SSHAddFailed, "SSH key path cannot be empty")
	}
	if strings.HasSuffix(strings.ToLower(expanded), ".pub") {
		return domain.NewProtocolError(
			errcodes.SSHKeyPublicFile,
			"select the private key file rather than the .pub public key",
		)
	}

	res, err := m.runner.Run(ctx, oscommands.CmdSpec{
		Program: "ssh-add",
		Args:    []string{expanded},
		Env:     oscommands.MergeEnv(os.Environ(), "SSH_ASKPASS_REQUIRE=never", "DISPLAY="),
		Timeout: 10 * time.Second,
	})
	if err != nil {
		return domain.NewUnknownError(errcodes.SSHAddFailed, err.Error()).WithCause(err)
	}
	if res.ExitCode != 0 {
		combined := strings.ToLower(string(res.Stderr) + "\n" + string(res.Stdout))
		switch {
		case strings.Contains(combined, "could not open a connection to your authentication agent") ||
			strings.Contains(combined, "error connecting to agent"):
			return domain.NewProtocolError(errcodes.SSHAgentNotRunning, "ssh-agent is not running")
		case strings.Contains(combined, "passphrase"):
			return domain.NewCredentialError(errcodes.SSHKeyPassphrase, "private key requires a passphrase")
		default:
			return domain.NewProtocolError(errcodes.SSHAddExit, strings.TrimSpace(string(res.Stderr)))
		}
	}
	return nil
}

// RemoveKey removes a private key from ssh-agent (`ssh-add -d <path>`).
func (m *Manager) RemoveKey(ctx context.Context, path string) error {
	expanded := expandHome(strings.TrimSpace(path))
	res, err := m.runner.Run(ctx, oscommands.CmdSpec{
		Program: "ssh-add",
		Args:    []string{"-d", expanded},
		Timeout: 10 * time.Second,
	})
	if err != nil || res.ExitCode != 0 {
		msg := strings.TrimSpace(string(res.Stderr))
		if err != nil {
			msg = err.Error()
		}
		return domain.NewProtocolError(errcodes.SSHDeleteFailed, msg)
	}
	return nil
}

// TestConnection tests SSH authentication via `ssh -T -o BatchMode=yes -o ConnectTimeout=10 <user>@<host>`.
func (m *Manager) TestConnection(ctx context.Context, host, user string) (string, bool, error) {
	trimmedHost := strings.TrimSpace(host)
	if trimmedHost == "" {
		trimmedHost = "github.com"
	}
	target := trimmedHost
	if strings.TrimSpace(user) != "" {
		target = strings.TrimSpace(user) + "@" + trimmedHost
	} else {
		target = "git@" + trimmedHost
	}

	res, err := m.runner.Run(ctx, oscommands.CmdSpec{
		Program: "ssh",
		Args:    []string{"-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", target},
		Timeout: 15 * time.Second,
	})
	if err != nil {
		return "", false, domain.NewNetworkError(errcodes.SSHSpawnFailed, err.Error()).WithCause(err)
	}
	combined := strings.TrimSpace(string(res.Stderr) + "\n" + string(res.Stdout))
	lower := strings.ToLower(combined)
	// GitHub returns exit code 1 with "successfully authenticated, but GitHub does not provide shell access."
	if res.ExitCode == 0 || strings.Contains(lower, "successfully authenticated") || strings.Contains(lower, "welcome to gitlab") {
		return combined, true, nil
	}
	return combined, false, nil
}

// StartWindowsAgentService attempts to start the Windows OpenSSH Authentication Agent service.
func (m *Manager) StartWindowsAgentService(ctx context.Context) error {
	if runtime.GOOS != "windows" {
		return nil
	}
	res, err := m.runner.Run(ctx, oscommands.CmdSpec{
		Program: "sc",
		Args:    []string{"start", "ssh-agent"},
		Timeout: 10 * time.Second,
	})
	if err != nil || res.ExitCode != 0 {
		return domain.NewPermissionError(
			errcodes.SSHAgentStartFailed,
			fmt.Sprintf("failed to start ssh-agent service: %s", strings.TrimSpace(string(res.Stderr))),
		)
	}
	return nil
}

func expandHome(p string) string {
	if p == "~" || strings.HasPrefix(p, "~/") || strings.HasPrefix(p, `~\`) {
		if home, err := os.UserHomeDir(); err == nil && home != "" {
			return filepath.Join(home, p[1:])
		}
	}
	return p
}
