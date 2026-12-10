package oscommands

import (
	"context"
	"errors"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"sync"
	"testing"
	"time"
)

func TestStartWaitUnreapedExit128NotCanceled(t *testing.T) {
	release := make(chan struct{})
	entered := make(chan struct{})
	var once sync.Once
	prev := testBeforeProcessWait
	testBeforeProcessWait = func() {
		once.Do(func() { close(entered) })
		<-release
	}
	t.Cleanup(func() {
		testBeforeProcessWait = prev
		select {
		case <-release:
		default:
			close(release)
		}
	})
	ctx, cancel := context.WithCancel(context.Background())
	spec := CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		spec.Program = "cmd"
		spec.Args = []string{"/c", "exit 128"}
	} else {
		spec.Program = "sh"
		spec.Args = []string{"-c", "exit 128"}
	}
	started, err := NewExecRunner().Start(ctx, spec)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	select {
	case <-entered:
	case <-time.After(2 * time.Second):
		t.Fatal("process wait was not held before the reap")
	}
	time.Sleep(200 * time.Millisecond)
	cancel()
	time.Sleep(50 * time.Millisecond)
	close(release)
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("unreaped exit 128 was reported as %v", err)
	}
	if err != nil || code != 128 {
		t.Fatalf("result = %d, %v; want exit 128", code, err)
	}
}

// TestStartWaitExit1AfterLiveProbeNotCanceled covers a child that is still
// alive at the cancellation liveness probe and then exits 1 before taskkill
// or Process.Kill. That natural exit stays 1. A process that is still running
// and is ended by the kill still reports cancellation.
func TestStartWaitExit1AfterLiveProbeNotCanceled(t *testing.T) {
	stop := filepath.Join(t.TempDir(), "stop")
	prev := testBeforeCancellationKill
	entered := make(chan struct{})
	var once sync.Once
	testBeforeCancellationKill = func(cmd *exec.Cmd) {
		once.Do(func() { close(entered) })
		if err := os.WriteFile(stop, []byte("x"), 0o644); err != nil {
			return
		}
		deadline := time.Now().Add(8 * time.Second)
		for processStillRunning(cmd) && time.Now().Before(deadline) {
			time.Sleep(15 * time.Millisecond)
		}
	}
	t.Cleanup(func() { testBeforeCancellationKill = prev })

	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	spec := exitAfterStopSpec(t, stop)
	started, err := NewExecRunner().Start(ctx, spec)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	time.Sleep(200 * time.Millisecond)
	cancel()
	select {
	case <-entered:
	case <-time.After(3 * time.Second):
		t.Fatal("liveness probe did not observe a live child")
	}
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("exit 1 after the liveness probe was reported as %v", err)
	}
	if err != nil || code != 1 {
		t.Fatalf("result = %d, %v; want exit 1", code, err)
	}

	testBeforeCancellationKill = nil
	ctx, cancel = context.WithCancel(context.Background())
	t.Cleanup(cancel)
	running := CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		running.Program = "cmd"
		running.Args = []string{"/c", "ping -n 30 127.0.0.1"}
	} else {
		running.Program = "sh"
		running.Args = []string{"-c", "sleep 30"}
	}
	live, err := NewExecRunner().Start(ctx, running)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, live.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, live.Stderr) }()
	time.Sleep(100 * time.Millisecond)
	cancel()
	_, err = live.Wait()
	if runtime.GOOS == "windows" {
		if !errors.Is(err, context.Canceled) {
			t.Fatalf("kill of a running process returned %v, want context.Canceled", err)
		}
		return
	}
	// Process.Kill returns nil for a live child and for a zombie. That nil is
	// not a cancellation claim, so the OS signal status is kept.
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("nil kill was reported as %v", err)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) || exitErr.ExitCode() >= 0 {
		t.Fatalf("kill of a running process = %v, want the OS signal status", err)
	}
}

func exitAfterStopSpec(t *testing.T, stop string) CmdSpec {
	t.Helper()
	spec := CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		script := filepath.Join(t.TempDir(), "waitstop.cmd")
		body := "@echo off\r\n:loop\r\nif exist \"" + stop + "\" exit /b 1\r\nping -n 1 127.0.0.1 >nul\r\ngoto loop\r\n"
		if err := os.WriteFile(script, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
		spec.Program = "cmd"
		spec.Args = []string{"/d", "/s", "/c", `"` + script + `"`}
		return spec
	}
	spec.Program = "sh"
	spec.Args = []string{"-c", "while [ ! -f \"$1\" ]; do sleep 0.05; done; exit 1", "sh", stop}
	return spec
}
