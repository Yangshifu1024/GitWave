//go:build darwin || linux

package oscommands

import (
	"bufio"
	"context"
	"errors"
	"io"
	"os/exec"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"
)

// TestStartWaitGroupKillOfDescendantDoesNotCancel sends SIGKILL to the direct
// child itself, leaving a descendant in its process group. The cancellation
// group signal then reaches only that descendant and must not report the
// direct child's independent SIGKILL as context.Canceled.
func TestStartWaitGroupKillOfDescendantDoesNotCancel(t *testing.T) {
	release := make(chan struct{})
	var releaseOnce sync.Once
	releaseWait := func() { releaseOnce.Do(func() { close(release) }) }
	prevWait := testBeforeProcessWait
	testBeforeProcessWait = func() { <-release }
	prevKill := testBeforeCancellationKill
	entered := make(chan struct{})
	var enteredOnce sync.Once
	testBeforeCancellationKill = func(cmd *exec.Cmd) {
		enteredOnce.Do(func() { close(entered) })
		if err := syscall.Kill(cmd.Process.Pid, syscall.SIGKILL); err != nil {
			return
		}
		deadline := time.Now().Add(3 * time.Second)
		for !childAlreadyExited(cmd.Process.Pid) && time.Now().Before(deadline) {
			time.Sleep(5 * time.Millisecond)
		}
	}
	t.Cleanup(func() {
		testBeforeProcessWait = prevWait
		testBeforeCancellationKill = prevKill
		releaseWait()
	})

	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	started, err := NewExecRunner().Start(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 60 & echo $!; wait"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Kill(-started.Pid, syscall.SIGKILL) })
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()

	line := make(chan string, 1)
	go func() {
		s, _ := bufio.NewReader(started.Stdout).ReadString('\n')
		line <- s
	}()
	var sleepPid int
	select {
	case s := <-line:
		sleepPid, err = strconv.Atoi(strings.TrimSpace(s))
		if err != nil || sleepPid <= 0 {
			t.Fatalf("descendant pid %q: %v", s, err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("descendant pid was not printed")
	}

	cancel()
	select {
	case <-entered:
	case <-time.After(3 * time.Second):
		t.Fatal("liveness probe did not observe the live direct child")
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(sleepPid, 0); err != nil {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if err := syscall.Kill(sleepPid, 0); err == nil {
		t.Fatalf("descendant %d was still running after the group signal", sleepPid)
	}

	releaseWait()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("independent SIGKILL was reported as %v", err)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("code=%d err=%v, want the direct child's SIGKILL", code, err)
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	if !ok || !status.Signaled() || status.Signal() != syscall.SIGKILL {
		t.Fatalf("status = %#v, want SIGKILL", exitErr.Sys())
	}
}
