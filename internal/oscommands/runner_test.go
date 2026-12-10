package oscommands_test

import (
	"bytes"
	"context"
	"errors"
	"io"
	"os"
	"os/exec"
	"runtime"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestStartWaitPreservesExit128(t *testing.T) {
	runner := oscommands.NewExecRunner()
	spec := oscommands.CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		spec.Program = "cmd"
		spec.Args = []string{"/c", "exit 128"}
	} else {
		spec.Program = "sh"
		spec.Args = []string{"-c", "exit 128"}
	}
	started, err := runner.Start(context.Background(), spec)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) {
		t.Fatalf("exit 128 was reported as cancellation: %v", err)
	}
	if err != nil {
		t.Fatal(err)
	}
	if code != 128 {
		t.Fatalf("exit code = %d, want 128", code)
	}
}

func TestStartWaitKeepsExit128AfterLaterCancel(t *testing.T) {
	runner := oscommands.NewExecRunner()
	ctx, cancel := context.WithCancel(context.Background())
	spec := oscommands.CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		spec.Program = "cmd"
		spec.Args = []string{"/c", "exit 128"}
	} else {
		spec.Program = "sh"
		spec.Args = []string{"-c", "exit 128"}
	}
	started, err := runner.Start(ctx, spec)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	time.Sleep(200 * time.Millisecond)
	cancel()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("completed exit 128 was reported as %v", err)
	}
	if err != nil {
		t.Fatal(err)
	}
	if code != 128 {
		t.Fatalf("exit code = %d, want 128", code)
	}

	ctx, cancel = context.WithCancel(context.Background())
	running := oscommands.CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		running.Program = "cmd"
		running.Args = []string{"/c", "ping -n 30 127.0.0.1"}
	} else {
		running.Program = "sh"
		running.Args = []string{"-c", "sleep 30"}
	}
	live, err := runner.Start(ctx, running)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, live.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, live.Stderr) }()
	cancel()
	_, err = live.Wait()
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("canceled running process returned %v", err)
	}
}

func TestStartWaitKeepsSignalIfAlreadyReaped(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("SIGTERM reap is a Unix Wait behavior")
	}
	runner := oscommands.NewExecRunner()
	stdinR, stdinW, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	defer stdinW.Close()
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	started, err := runner.Start(ctx, oscommands.CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 30"},
		Stdin:   stdinR,
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	if err := syscall.Kill(started.Pid, syscall.SIGTERM); err != nil {
		t.Fatal(err)
	}
	time.Sleep(300 * time.Millisecond)
	cancel()
	time.Sleep(50 * time.Millisecond)
	_ = stdinW.Close()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("already reaped SIGTERM was reported as %v", err)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("code=%d err=%v, want the SIGTERM status", code, err)
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	if !ok || status.Signal() != syscall.SIGTERM {
		t.Fatalf("status = %#v, want SIGTERM", exitErr.Sys())
	}
}

func TestStartWaitRepeatDoesNotBlock(t *testing.T) {
	runner := oscommands.NewExecRunner()
	spec := oscommands.CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		spec.Program = "cmd"
		spec.Args = []string{"/c", "exit 7"}
	} else {
		spec.Program = "sh"
		spec.Args = []string{"-c", "exit 7"}
	}
	started, err := runner.Start(context.Background(), spec)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()

	type result struct {
		code int
		err  error
	}
	results := make(chan result, 2)
	var ready sync.WaitGroup
	ready.Add(2)
	var goWait sync.WaitGroup
	goWait.Add(2)
	for i := 0; i < 2; i++ {
		go func() {
			ready.Done()
			code, err := started.Wait()
			results <- result{code, err}
			goWait.Done()
		}()
	}
	ready.Wait()
	done := make(chan struct{})
	go func() {
		goWait.Wait()
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(3 * time.Second):
		t.Fatal("concurrent Wait blocked")
	}
	first := <-results
	second := <-results
	if first.code != 7 || first.err != nil || second.code != first.code || second.err != nil {
		t.Fatalf("concurrent results = %+v %+v", first, second)
	}
	again := make(chan result, 1)
	go func() {
		code, err := started.Wait()
		again <- result{code, err}
	}()
	select {
	case got := <-again:
		if got.code != 7 || got.err != nil {
			t.Fatalf("repeated Wait = %+v", got)
		}
	case <-time.After(time.Second):
		t.Fatal("second Wait blocked")
	}
}

func TestStartWaitWindowsKillExit1IsCancellation(t *testing.T) {
	if runtime.GOOS != "windows" {
		t.Skip("Windows reports Process.Kill as exit 1; this test was not run")
	}
	runner := oscommands.NewExecRunner()
	natural, err := runner.Start(context.Background(), oscommands.CmdSpec{
		Program: "cmd",
		Args:    []string{"/c", "exit 1"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, natural.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, natural.Stderr) }()
	code, err := natural.Wait()
	if err != nil || code != 1 {
		t.Fatalf("natural exit = %d, %v; want exit 1", code, err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	live, err := runner.Start(ctx, oscommands.CmdSpec{
		Program: "cmd",
		Args:    []string{"/c", "ping -n 30 127.0.0.1"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, live.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, live.Stderr) }()
	cancel()
	code, err = live.Wait()
	if code == 1 || !errors.Is(err, context.Canceled) {
		t.Fatalf("cancellation kill reported as %d, %v; want context.Canceled", code, err)
	}
}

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
