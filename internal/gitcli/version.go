package gitcli

import (
	"context"
	"fmt"
	"os/exec"
	"strconv"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/oscommands"
)

// GitVersion represents a parsed semantic Git version.
type GitVersion struct {
	Major int
	Minor int
	Patch int
	Raw   string
}

// MinGitVersion is the minimum Git CLI version required by GitWave.
var MinGitVersion = GitVersion{Major: 2, Minor: 32, Patch: 0}

// String formats the major.minor.patch version string.
func (v GitVersion) String() string {
	return fmt.Sprintf("%d.%d.%d", v.Major, v.Minor, v.Patch)
}

// AtLeast reports whether v is greater than or equal to min.
func (v GitVersion) AtLeast(min GitVersion) bool {
	if v.Major != min.Major {
		return v.Major > min.Major
	}
	if v.Minor != min.Minor {
		return v.Minor > min.Minor
	}
	return v.Patch >= min.Patch
}

// ParseGitVersion parses `git --version` output across Linux, macOS Apple Git, and Git for Windows.
func ParseGitVersion(output string) (GitVersion, error) {
	trimmed := strings.TrimSpace(output)
	if trimmed == "" {
		return GitVersion{}, fmt.Errorf("empty git --version output")
	}
	for _, field := range strings.Fields(trimmed) {
		parts := strings.Split(field, ".")
		if len(parts) < 2 {
			continue
		}
		major, err1 := strconv.Atoi(parts[0])
		minor, err2 := strconv.Atoi(parts[1])
		if err1 != nil || err2 != nil {
			continue
		}
		patch := 0
		if len(parts) >= 3 {
			// Handle "2.47.1.windows.1" or "2.39.0-rc1".
			pToken := parts[2]
			if dash := strings.IndexByte(pToken, '-'); dash >= 0 {
				pToken = pToken[:dash]
			}
			if p, err := strconv.Atoi(pToken); err == nil {
				patch = p
			}
		}
		return GitVersion{
			Major: major,
			Minor: minor,
			Patch: patch,
			Raw:   trimmed,
		}, nil
	}
	return GitVersion{}, fmt.Errorf("unrecognized git --version output: %q", trimmed)
}

// ResolveGitBinary finds the git executable path or returns GitBinaryMissing.
func ResolveGitBinary(gitBinary string) (string, error) {
	if gitBinary != "" {
		return gitBinary, nil
	}
	path, err := exec.LookPath("git")
	if err != nil {
		return "", domain.NewProtocolErrorWith(
			errcodes.GitBinaryMissing,
			fmt.Sprintf("git executable not found in PATH (requires >= %s)", MinGitVersion.String()),
			domain.ErrorParam{Key: "required", Value: MinGitVersion.String()},
		).WithCause(err)
	}
	return path, nil
}

// CheckGitVersion verifies git exists and satisfies MinGitVersion (>= 2.32.0).
func CheckGitVersion(ctx context.Context, runner oscommands.CmdRunner, gitBinary string) (GitVersion, error) {
	resolved, err := ResolveGitBinary(gitBinary)
	if err != nil {
		return GitVersion{}, err
	}
	if runner == nil {
		runner = oscommands.NewExecRunner()
	}
	res, err := runner.Run(ctx, oscommands.CmdSpec{
		Program: resolved,
		Args:    []string{"--version"},
	})
	if err != nil {
		return GitVersion{}, domain.NewProtocolErrorWith(
			errcodes.GitBinaryMissing,
			fmt.Sprintf("git executable failed to run: %v", err),
			domain.ErrorParam{Key: "required", Value: MinGitVersion.String()},
		).WithCause(err)
	}
	if res.ExitCode != 0 {
		return GitVersion{}, domain.NewProtocolErrorWith(
			errcodes.GitBinaryMissing,
			fmt.Sprintf("git --version exited with %d: %s", res.ExitCode, strings.TrimSpace(string(res.Stderr))),
			domain.ErrorParam{Key: "required", Value: MinGitVersion.String()},
		)
	}
	ver, err := ParseGitVersion(string(res.Stdout))
	if err != nil {
		return GitVersion{}, domain.NewProtocolErrorWith(
			errcodes.GitVersionUnsupported,
			err.Error(),
			domain.ErrorParam{Key: "found", Value: strings.TrimSpace(string(res.Stdout))},
			domain.ErrorParam{Key: "required", Value: MinGitVersion.String()},
		).WithCause(err)
	}
	if !ver.AtLeast(MinGitVersion) {
		return ver, domain.NewProtocolErrorWith(
			errcodes.GitVersionUnsupported,
			fmt.Sprintf("git %s is older than required %s", ver.String(), MinGitVersion.String()),
			domain.ErrorParam{Key: "found", Value: ver.String()},
			domain.ErrorParam{Key: "required", Value: MinGitVersion.String()},
		)
	}
	return ver, nil
}
