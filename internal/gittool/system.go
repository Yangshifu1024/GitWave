package gittool

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
)

// Git resolves an installed Git without consulting the application's directory.
func Git() (string, error) {
	if path, err := exec.LookPath("git"); err == nil && filepath.IsAbs(path) {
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
		if path, err := exec.LookPath(candidate); err == nil {
			return path, nil
		}
	}
	return "", fmt.Errorf("Git was not found. Install Git, add it to PATH, and try again")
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
