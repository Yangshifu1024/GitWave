package gittool

import (
	"context"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"sync/atomic"
	"time"

	"gitwave.work/internal/process"
)

var ErrGitNotFound = errors.New("Git was not found. Install Git or choose its executable in Settings → General")
var preferredGit atomic.Pointer[string]

// SetPreferredGit sets the executable used for new repository handles.
func SetPreferredGit(path string) {
	preferredGit.Store(&path)
}

func checkGitPath(path string) error {
	name := "git"
	if runtime.GOOS == "windows" {
		name = "git.exe"
	}
	if !filepath.IsAbs(path) || !strings.EqualFold(filepath.Base(path), name) {
		return fmt.Errorf("select the full path to %s", name)
	}
	// Windows executable lookup can append a PATHEXT suffix to a missing path.
	info, err := os.Stat(path)
	if err != nil {
		return fmt.Errorf("configured Git executable %s is unavailable: %v", path, err)
	}
	if !info.Mode().IsRegular() {
		return fmt.Errorf("configured Git executable %s is not a regular file", path)
	}
	return nil
}

// GitVersion checks that the selected executable can run Git.
func GitVersion(ctx context.Context, path string) (string, error) {
	if err := checkGitPath(path); err != nil {
		return "", err
	}
	if err := checkMacGitShim(path); err != nil {
		return "", err
	}
	cmd := exec.CommandContext(ctx, path, "--version")
	process.Hide(cmd)
	var output versionOutput
	cmd.Stdout = &output
	cmd.WaitDelay = time.Second
	if err := cmd.Run(); err != nil {
		return "", fmt.Errorf("unable to run Git at %s: %w", path, err)
	}
	version, ok := strings.CutPrefix(strings.TrimSpace(output.String()), "git version ")
	if !ok || version == "" || strings.ContainsAny(version, "\r\n") {
		return "", fmt.Errorf("%s did not report a Git version", path)
	}
	return version, nil
}

type versionOutput struct{ strings.Builder }

func (b *versionOutput) Write(data []byte) (int, error) {
	if len(data) > 1024-b.Len() {
		return 0, errors.New("Git version output exceeds 1024 bytes")
	}
	return b.Builder.Write(data)
}

// Git resolves an installed Git without consulting the application's directory.
func Git() (string, error) {
	if configured := preferredGit.Load(); configured != nil && *configured != "" {
		if err := checkGitPath(*configured); err != nil {
			return "", err
		}
		path, err := exec.LookPath(*configured)
		if err != nil {
			return "", fmt.Errorf("configured Git executable %s is unavailable: %v", *configured, err)
		}
		if err := checkMacGitShim(path); err != nil {
			return "", err
		}
		return path, nil
	}
	if path, err := exec.LookPath("git"); err == nil && filepath.IsAbs(path) && checkMacGitShim(path) == nil {
		return path, nil
	}
	var candidates []string
	switch runtime.GOOS {
	case "darwin":
		candidates = []string{"/opt/homebrew/bin/git", "/usr/local/bin/git", "/usr/bin/git"}
	case "windows":
		for _, location := range []string{os.Getenv("ProgramW6432"), os.Getenv("ProgramFiles"), os.Getenv("LOCALAPPDATA")} {
			if filepath.IsAbs(location) {
				candidates = append(candidates, filepath.Join(location, "Git", "cmd", "git.exe"))
				candidates = append(candidates, filepath.Join(location, "Programs", "Git", "cmd", "git.exe"))
			}
		}
	case "linux":
		candidates = []string{"/usr/local/bin/git", "/usr/bin/git"}
	}
	for _, candidate := range candidates {
		if path, err := exec.LookPath(candidate); err == nil && checkMacGitShim(path) == nil {
			return path, nil
		}
	}
	return "", ErrGitNotFound
}

// Apple's /usr/bin/git is a launcher and can present an installation prompt.
func checkMacGitShim(path string) error {
	if runtime.GOOS != "darwin" {
		return nil
	}
	if filepath.Clean(path) != "/usr/bin/git" {
		candidate, candidateErr := os.Stat(path)
		shim, shimErr := os.Stat("/usr/bin/git")
		if candidateErr != nil || shimErr != nil || !os.SameFile(candidate, shim) {
			return nil
		}
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	output, err := exec.CommandContext(ctx, "/usr/bin/xcode-select", "--print-path").Output()
	if err == nil {
		tool := filepath.Join(strings.TrimSpace(string(output)), "usr", "bin", "git")
		if _, err := exec.LookPath(tool); err == nil {
			return nil
		}
	}
	return ErrGitNotFound
}

// Environment keeps Git, transport helpers and Git LFS on the same toolchain
// without changing the desktop process's PATH or user configuration.
func Environment(env []string, git, lfs string) []string {
	paths := []string{filepath.Dir(git)}
	if lfs != "" && !slices.Contains(paths, filepath.Dir(lfs)) {
		paths = append(paths, filepath.Dir(lfs))
	}
	separator := string(os.PathListSeparator)
	prefix := strings.Join(paths, separator)
	for i := len(env) - 1; i >= 0; i-- {
		key, value, _ := strings.Cut(env[i], "=")
		if key == "PATH" || (runtime.GOOS == "windows" && strings.EqualFold(key, "PATH")) {
			if value == prefix || strings.HasPrefix(value, prefix+separator) {
				return env
			}
			if value != "" {
				prefix += separator + value
			}
			break
		}
	}
	return append(env, "PATH="+prefix)
}
