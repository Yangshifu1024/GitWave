package oscommands_test

import (
	"bytes"
	"context"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestExecRunnerLargeStdoutNoDeadlock(t *testing.T) {
	runner := oscommands.NewExecRunner()
	var spec oscommands.CmdSpec
	if runtime.GOOS == "windows" {
		spec = oscommands.CmdSpec{
			Program: "powershell",
			Args:    []string{"-NoProfile", "-Command", "'a' * 200000"},
		}
	} else {
		spec = oscommands.CmdSpec{
			Program: "sh",
			Args:    []string{"-c", "head -c 200000 /dev/zero | tr '\\0' 'a'"},
		}
	}

	res, err := runner.Run(context.Background(), spec)
	if err != nil {
		t.Fatalf("Run failed: %v", err)
	}
	if res.ExitCode != 0 {
		t.Fatalf("ExitCode = %d, stderr=%s", res.ExitCode, res.Stderr)
	}
	if len(res.Stdout) < 150_000 {
		t.Fatalf("expected large stdout, got %d bytes", len(res.Stdout))
	}
}

func TestExecRunnerTimeoutKillsProcessTreePromptly(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("POSIX shell grandchild test")
	}
	runner := oscommands.NewExecRunner()
	start := time.Now()
	spec := oscommands.CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 30 & wait"},
		Timeout: 150 * time.Millisecond,
	}
	_, err := runner.Run(context.Background(), spec)
	elapsed := time.Since(start)
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("expected DeadlineExceeded, got %v", err)
	}
	if elapsed > 2*time.Second {
		t.Fatalf("kill took too long: %v", elapsed)
	}
}

func TestExecRunnerPreCanceledContextDoesNotStart(t *testing.T) {
	runner := oscommands.NewExecRunner()
	dir := t.TempDir()
	sentinel := filepath.Join(dir, "sentinel")
	spec := writeSentinelSpec(sentinel)

	// Prove the command would create the file when the context is still live,
	// so a missing sentinel later means the process did not start.
	control, err := runner.Run(context.Background(), spec)
	if err != nil || control.ExitCode != 0 {
		t.Fatalf("control run failed: exit=%d err=%v stderr=%s", control.ExitCode, err, control.Stderr)
	}
	if _, err := os.Stat(sentinel); err != nil {
		t.Fatalf("control run did not create sentinel: %v", err)
	}
	if err := os.Remove(sentinel); err != nil {
		t.Fatal(err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	start := time.Now()
	res, err := runner.Run(ctx, spec)
	elapsed := time.Since(start)
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("expected context.Canceled, got %v", err)
	}
	if res.ExitCode != -1 {
		t.Fatalf("ExitCode = %d, want -1", res.ExitCode)
	}
	if _, statErr := os.Stat(sentinel); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("command ran despite canceled context (stat err=%v)", statErr)
	}
	if elapsed > 2*time.Second {
		t.Fatalf("canceled run took too long: %v", elapsed)
	}
}

func TestExecRunnerAlreadyDoneContextNeverSucceeds(t *testing.T) {
	runner := oscommands.NewExecRunner()
	spec := exitZeroSpec()

	// A fast command used to finish in the same instant the context was
	// already done. select could take waitDone and return exit 0. Repeat
	// enough times to catch that race.
	const attempts = 30

	t.Run("canceled before run", func(t *testing.T) {
		ctx, cancel := context.WithCancel(context.Background())
		defer cancel()
		cancel()
		for i := 0; i < attempts; i++ {
			assertDoneContextFailure(t, runner, ctx, spec, i)
		}
	})

	t.Run("already expired", func(t *testing.T) {
		ctx, cancel := context.WithTimeout(context.Background(), time.Nanosecond)
		defer cancel()
		<-ctx.Done()
		for i := 0; i < attempts; i++ {
			assertDoneContextFailure(t, runner, ctx, spec, i)
		}
	})
}

func assertDoneContextFailure(t *testing.T, runner *oscommands.ExecRunner, ctx context.Context, spec oscommands.CmdSpec, attempt int) {
	t.Helper()
	start := time.Now()
	res, err := runner.Run(ctx, spec)
	elapsed := time.Since(start)
	if elapsed > 2*time.Second {
		t.Fatalf("attempt %d took %v", attempt, elapsed)
	}
	if err == nil && res.ExitCode == 0 {
		t.Fatalf("attempt %d returned success after context was done", attempt)
	}
	if !errors.Is(err, context.Canceled) && !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("attempt %d err = %v, want context.Canceled or context.DeadlineExceeded", attempt, err)
	}
	if res.ExitCode != -1 {
		t.Fatalf("attempt %d ExitCode = %d, want -1", attempt, res.ExitCode)
	}
}

// writeSentinelSpec runs a command that creates path. Windows uses
// PowerShell; other platforms use POSIX sh. The pre-start cancel test skips
// no platform: neither command is a process-tree assumption.
func writeSentinelSpec(path string) oscommands.CmdSpec {
	if runtime.GOOS == "windows" {
		quoted := strings.ReplaceAll(path, "'", "''")
		return oscommands.CmdSpec{
			Program: "powershell",
			Args: []string{
				"-NoProfile",
				"-Command",
				"Set-Content -LiteralPath '" + quoted + "' -Value ran",
			},
		}
	}
	return oscommands.CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "touch -- \"$1\"", "sh", path},
	}
}

func exitZeroSpec() oscommands.CmdSpec {
	if runtime.GOOS == "windows" {
		return oscommands.CmdSpec{
			Program: "cmd",
			Args:    []string{"/c", "exit 0"},
		}
	}
	return oscommands.CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "exit 0"},
	}
}

func TestGitCmdBuilderInjectsDefaultsAndRedactions(t *testing.T) {
	builder := oscommands.GitCmdBuilder{
		GitBinary: "/usr/bin/git",
		ProxyFunc: func() oscommands.ProxyConfig {
			return oscommands.ProxyConfig{
				HTTPSProxy: "http://alice:s3cr3t@127.0.0.1:7890",
				NOProxy:    "localhost",
			}
		},
	}
	spec := builder.Build("/repo", true, false, "status", "--porcelain=v2")
	if spec.Dir != "/repo" || spec.Program != "/usr/bin/git" {
		t.Fatalf("unexpected spec: %+v", spec)
	}
	wantPrefix := []string{"-c", "core.quotepath=false", "-c", "color.ui=false", "status", "--porcelain=v2"}
	if strings.Join(spec.Args, "|") != strings.Join(wantPrefix, "|") {
		t.Fatalf("Args = %v, want %v", spec.Args, wantPrefix)
	}
	for k, want := range map[string]string{
		"LC_ALL":              "C",
		"GIT_TERMINAL_PROMPT": "0",
		"GIT_OPTIONAL_LOCKS":  "0",
		"GCM_INTERACTIVE":     "never",
		"HTTPS_PROXY":         "http://alice:s3cr3t@127.0.0.1:7890",
		"NO_PROXY":            "localhost",
	} {
		got, ok := oscommands.EnvValue(spec.Env, k)
		if !ok || got != want {
			t.Fatalf("env %s = (%q, %v), want %q", k, got, ok, want)
		}
	}
	sanitized := oscommands.SanitizeLogArgs([]string{"clone", "http://alice:s3cr3t@127.0.0.1:7890"}, spec.LogRedactions)
	if bytes.Contains([]byte(sanitized[1]), []byte("s3cr3t")) {
		t.Fatalf("secret leaked in sanitized args: %v", sanitized)
	}
}

func TestBuilderSnapshotsEnvironmentButRefreshesProxy(t *testing.T) {
	const key = "GITWAVE_BUILDER_TEST"
	t.Setenv(key, "before")
	proxy := "http://first.test"
	b := oscommands.NewGitCmdBuilder("git", func() oscommands.ProxyConfig { return oscommands.ProxyConfig{HTTPSProxy: proxy} })
	before := b.Build(".", true, false, "blame")
	t.Setenv(key, "after")
	proxy = "http://second.test"
	after := b.Build(".", true, false, "status")
	for _, tc := range []struct {
		env       []string
		key, want string
	}{{after.Env, key, "before"}, {before.Env, "HTTPS_PROXY", "http://first.test"}, {after.Env, "HTTPS_PROXY", "http://second.test"}} {
		if got, _ := oscommands.EnvValue(tc.env, tc.key); got != tc.want {
			t.Errorf("%s=%q want %q", tc.key, got, tc.want)
		}
	}
	if before.Timeout != 0 || after.Timeout != 0 || b.Build(".", true, false, "log").Timeout != 0 || b.Build(".", true, false, "--version").Timeout <= 0 {
		t.Fatal("unexpected Git operation budgets")
	}
}
