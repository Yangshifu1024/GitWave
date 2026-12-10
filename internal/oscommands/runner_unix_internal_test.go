//go:build darwin || linux

package oscommands

import (
	"bufio"
	"context"
	"errors"
	"io"
	"os"
	"os/exec"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"
)

// platformCaptured reports the identity this OS actually stored.
// Darwin uses the audit pid version. Linux uses a pidfd, whose version stays zero.
func platformCaptured(id procToken) bool {
	if runtime.GOOS == "linux" {
		return id.handle > 0
	}
	return id.version != 0
}

// TestStartWaitGroupKillOfDescendantDoesNotCancel sends SIGKILL to the direct
// child itself, leaving a descendant in its process group. The cancellation
// group signal then reaches only that descendant and must not report the
// direct child's independent SIGKILL as context.Canceled.
func TestStartWaitGroupKillOfDescendantDoesNotCancel(t *testing.T) {
	release := make(chan struct{})
	var releaseOnce sync.Once
	releaseWait := func() { releaseOnce.Do(func() { close(release) }) }
	prevWait := swapTestBeforeProcessWait(func() { <-release })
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
		swapTestBeforeProcessWait(prevWait)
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
	for !childAlreadyExited(started.Pid) && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	time.Sleep(30 * time.Millisecond)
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

// TestStartWaitLateSIGKILLOfUnreapedChildIsNotCancel kills the direct child
// after it was observed alive and before the cancellation signal. That later
// SIGKILL of the unreaped pid returns success and must not be context.Canceled.
func TestStartWaitLateSIGKILLOfUnreapedChildIsNotCancel(t *testing.T) {
	release := make(chan struct{})
	var releaseOnce sync.Once
	releaseWait := func() { releaseOnce.Do(func() { close(release) }) }
	prevWait := swapTestBeforeProcessWait(func() { <-release })
	prevSignal := testBeforeDirectSignal
	testBeforeDirectSignal = func(cmd *exec.Cmd) {
		if err := syscall.Kill(cmd.Process.Pid, syscall.SIGKILL); err != nil {
			return
		}
		deadline := time.Now().Add(3 * time.Second)
		for !childAlreadyExited(cmd.Process.Pid) && time.Now().Before(deadline) {
			time.Sleep(5 * time.Millisecond)
		}
	}
	t.Cleanup(func() {
		swapTestBeforeProcessWait(prevWait)
		testBeforeDirectSignal = prevSignal
		releaseWait()
	})

	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	started, err := NewExecRunner().Start(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 30"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Kill(started.Pid, syscall.SIGKILL) })
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	time.Sleep(100 * time.Millisecond)
	cancel()
	deadline := time.Now().Add(3 * time.Second)
	for !childAlreadyExited(started.Pid) && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	time.Sleep(30 * time.Millisecond)
	releaseWait()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("SIGKILL of an unreaped child was reported as %v", err)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("code=%d err=%v, want the independent SIGKILL", code, err)
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	if !ok || !status.Signaled() || status.Signal() != syscall.SIGKILL {
		t.Fatalf("status = %#v, want SIGKILL", exitErr.Sys())
	}
}

// TestStartWaitCancelKillsDescendantsAfterReap reaps the direct child, then
// cancels. Descendants in its process group must die, and the child's own
// exit status must stay in place.
func TestStartWaitCancelKillsDescendantsAfterReap(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	started, err := NewExecRunner().Start(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 60 & echo $!; exit 0"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = syscall.Kill(-started.Pid, syscall.SIGKILL)
	})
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
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })

	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(started.Pid, 0); errors.Is(err, syscall.ESRCH) {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}
	if err := syscall.Kill(started.Pid, 0); !errors.Is(err, syscall.ESRCH) {
		t.Fatalf("direct child was not reaped: %v", err)
	}
	if err := syscall.Kill(sleepPid, 0); err != nil {
		t.Fatalf("descendant %d exited before cancel: %v", sleepPid, err)
	}
	cancel()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("reaped exit was reported as %v", err)
	}
	if err != nil || code != 0 {
		t.Fatalf("direct child = %d, %v; want exit 0", code, err)
	}
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(sleepPid, 0); err != nil {
			return
		}
		time.Sleep(10 * time.Millisecond)
	}
	t.Fatalf("descendant %d was still running after cancel", sleepPid)
}

// TestStartWaitCancelAfterReapUnblocksReaderWithoutWait reaps the direct
// child, then cancels without Wait. A reader blocked on the pipe the
// descendant inherited must see EOF, and the recycled group id is not signaled.
func TestStartWaitCancelAfterReapUnblocksReaderWithoutWait(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	var mu sync.Mutex
	var groups []int
	prev := testOnGroupSignal
	testOnGroupSignal = func(pid int) {
		mu.Lock()
		groups = append(groups, pid)
		mu.Unlock()
	}
	t.Cleanup(func() { testOnGroupSignal = prev })

	started, err := NewExecRunner().Start(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 60 & exit 0"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Kill(-started.Pid, syscall.SIGKILL) })
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, started.Stdout)
		close(eof)
	}()

	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(started.Pid, 0); errors.Is(err, syscall.ESRCH) {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}
	if err := syscall.Kill(started.Pid, 0); !errors.Is(err, syscall.ESRCH) {
		t.Fatalf("direct child was not reaped: %v", err)
	}
	select {
	case <-eof:
		t.Fatal("stdout closed before cancel; the descendant did not hold the pipe")
	case <-time.After(200 * time.Millisecond):
	}
	mu.Lock()
	groups = nil
	mu.Unlock()
	cancel()
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("stdout reader blocked; descendant was not terminated")
	}
	mu.Lock()
	got := append([]int(nil), groups...)
	mu.Unlock()
	if len(got) != 0 {
		t.Fatalf("signaled process group %v after the direct child was reaped", got)
	}
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("reaped exit was reported as %v", err)
	}
	if err != nil || code != 0 {
		t.Fatalf("direct child = %d, %v; want exit 0", code, err)
	}
}

func TestStartWaitSIGKILLAfterFinalProbeIsNotCancel(t *testing.T) {
	release := make(chan struct{})
	var releaseOnce sync.Once
	releaseWait := func() { releaseOnce.Do(func() { close(release) }) }
	prevWait := swapTestBeforeProcessWait(func() { <-release })
	prevProbe := testAfterFinalProbe
	testAfterFinalProbe = func(cmd *exec.Cmd) {
		if err := syscall.Kill(cmd.Process.Pid, syscall.SIGKILL); err != nil {
			return
		}
		deadline := time.Now().Add(3 * time.Second)
		for !childAlreadyExited(cmd.Process.Pid) && time.Now().Before(deadline) {
			time.Sleep(5 * time.Millisecond)
		}
	}
	t.Cleanup(func() {
		swapTestBeforeProcessWait(prevWait)
		testAfterFinalProbe = prevProbe
		releaseWait()
	})

	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	started, err := NewExecRunner().Start(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 30"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Kill(started.Pid, syscall.SIGKILL) })
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	time.Sleep(100 * time.Millisecond)
	cancel()
	deadline := time.Now().Add(3 * time.Second)
	for !childAlreadyExited(started.Pid) && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	time.Sleep(30 * time.Millisecond)
	releaseWait()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("SIGKILL after the final probe was reported as %v", err)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("code=%d err=%v, want the OS SIGKILL status", code, err)
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	if !ok || !status.Signaled() || status.Signal() != syscall.SIGKILL {
		t.Fatalf("status = %#v, want SIGKILL", exitErr.Sys())
	}
}

func TestStartWaitRecycledIdentityIsNotSignaled(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	started, err := NewExecRunner().Start(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 60 & echo $!; exit 0"},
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
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(started.Pid, 0); errors.Is(err, syscall.ESRCH) {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}
	replacement := exec.Command("sleep", "30")
	if err := replacement.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = replacement.Process.Kill()
		_, _ = replacement.Process.Wait()
	})
	cancel()
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(sleepPid, 0); err != nil {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if err := syscall.Kill(replacement.Process.Pid, 0); err != nil {
		t.Fatalf("replacement pid %d was signaled: %v", replacement.Process.Pid, err)
	}
	if err := syscall.Kill(sleepPid, 0); err == nil {
		t.Fatalf("captured descendant %d was not terminated", sleepPid)
	}
}

func TestStartWaitIndependentSIGKILLStaysSignal(t *testing.T) {
	release := make(chan struct{})
	var releaseOnce sync.Once
	releaseWait := func() { releaseOnce.Do(func() { close(release) }) }
	prevWait := swapTestBeforeProcessWait(func() { <-release })
	t.Cleanup(func() {
		swapTestBeforeProcessWait(prevWait)
		releaseWait()
	})

	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	started, err := NewExecRunner().Start(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 30"},
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Kill(started.Pid, syscall.SIGKILL) })
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	time.Sleep(100 * time.Millisecond)
	if err := syscall.Kill(started.Pid, syscall.SIGKILL); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for !childAlreadyExited(started.Pid) && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if !childAlreadyExited(started.Pid) {
		t.Fatal("independent SIGKILL did not leave an unreaped child")
	}
	// kill(2) returns nil for that zombie. The classifier must keep the signal.
	if err := syscall.Kill(started.Pid, syscall.SIGKILL); err != nil {
		t.Fatalf("zombie signal returned %v, want nil", err)
	}
	cancel()
	time.Sleep(50 * time.Millisecond)
	releaseWait()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("independent SIGKILL was reported as %v", err)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("code=%d err=%v, want the OS SIGKILL status", code, err)
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	if !ok || !status.Signaled() || status.Signal() != syscall.SIGKILL {
		t.Fatalf("status = %#v, want SIGKILL", exitErr.Sys())
	}
}

func TestStartWaitReusedPIDIsNotGivenCapturedIdentity(t *testing.T) {
	cmd := exec.Command("sleep", "30")
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	if err := afterProcessStart(cmd); err != nil {
		t.Fatal(err)
	}
	descendantMu.Lock()
	stored, ok := directChild[cmd.Process]
	descendantMu.Unlock()
	if !ok || !platformCaptured(stored) {
		t.Fatal("direct child identity was not captured before reap")
	}
	replacement := exec.Command("sleep", "30")
	if err := replacement.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = replacement.Process.Kill()
		_, _ = replacement.Process.Wait()
	})
	// Same start time as a replacement, with the captured version left in place.
	// A kill-time lookup would adopt the replacement's version and signal it.
	repl, ok := lookupProcIdentity(replacement.Process.Pid)
	if !ok {
		t.Fatal("replacement identity was not readable")
	}
	descendantMu.Lock()
	stored.pid = replacement.Process.Pid
	stored.start = repl.start
	stored.start2 = repl.start2
	directChild[cmd.Process] = stored
	descendantMu.Unlock()
	if err := signalLiveChild(cmd); err == nil {
		t.Fatal("kill path accepted a reused pid")
	}
	if err := syscall.Kill(replacement.Process.Pid, 0); err != nil {
		t.Fatalf("reused pid %d was signaled: %v", replacement.Process.Pid, err)
	}
	descendantMu.Lock()
	still, ok := directChild[cmd.Process]
	descendantMu.Unlock()
	if !ok || still.version != stored.version || still.handle != stored.handle {
		t.Fatal("reused pid was given the captured identity")
	}
}

func TestStartWaitReapedGroupIsNotResnapshotted(t *testing.T) {
	cmd := exec.Command("sh", "-c", "sleep 60 & echo $!; exit 0")
	configureProcAttr(cmd)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	if err := afterProcessStart(cmd); err != nil {
		t.Fatal(err)
	}
	noteExitedChild(cmd)
	if directChildState(cmd.Process.Pid) != childZombie {
		t.Fatalf("leader state after snapshot = %v, want unreaped zombie", directChildState(cmd.Process.Pid))
	}
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	sleepPid, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || sleepPid <= 0 {
		t.Fatalf("descendant pid %q: %v", line, err)
	}
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	descendantMu.Lock()
	var captured bool
	for _, id := range descendantIDs[cmd.Process] {
		if id.pid == sleepPid {
			captured = true
		}
	}
	descendantMu.Unlock()
	if !captured {
		t.Fatal("descendant was not captured while the original group was valid")
	}
	if err := cmd.Wait(); err != nil {
		t.Fatal(err)
	}
	replacement := exec.Command("sh", "-c", "sleep 30 & echo $!; sleep 30")
	configureProcAttr(replacement)
	replOut, err := replacement.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := replacement.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = replacement.Process.Kill()
		_, _ = replacement.Process.Wait()
	})
	replLine := make(chan string, 1)
	go func() {
		s, _ := bufio.NewReader(replOut).ReadString('\n')
		replLine <- s
	}()
	var replChild int
	select {
	case s := <-replLine:
		replChild, err = strconv.Atoi(strings.TrimSpace(s))
		if err != nil || replChild <= 0 {
			t.Fatalf("replacement descendant %q: %v", s, err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("replacement descendant was not printed")
	}
	t.Cleanup(func() { _ = syscall.Kill(replChild, syscall.SIGKILL) })
	// The leader number now names the replacement's group.
	originalPid := cmd.Process.Pid
	cmd.Process.Pid = replacement.Process.Pid
	snapshotDescendants(cmd)
	cmd.Process.Pid = originalPid
	descendantMu.Lock()
	for _, id := range descendantIDs[cmd.Process] {
		if id.pid == replChild || id.pid == replacement.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("reused group member %d was snapshotted", id.pid)
		}
	}
	descendantMu.Unlock()
	cleanupDescendants(cmd)
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(sleepPid, 0); err != nil {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if err := syscall.Kill(sleepPid, 0); err == nil {
		t.Fatalf("captured descendant %d was not terminated", sleepPid)
	}
	if err := syscall.Kill(replChild, 0); err != nil {
		t.Fatalf("reused group descendant %d was signaled: %v", replChild, err)
	}
	if err := syscall.Kill(replacement.Process.Pid, 0); err != nil {
		t.Fatalf("reused group leader %d was signaled: %v", replacement.Process.Pid, err)
	}
}

func TestStartWaitPIDReusedBeforeCaptureIsNotSignaled(t *testing.T) {
	cmd := exec.Command("sh", "-c", "sleep 60 & echo $!; exit 0")
	configureProcAttr(cmd)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	if err := afterProcessStart(cmd); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[cmd.Process]
		delete(descendantIDs, cmd.Process)
		direct := directChild[cmd.Process]
		delete(directChild, cmd.Process)
		delete(reapReady, cmd.Process)
		delete(killClaim, cmd.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	noteExitedChild(cmd)
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	sleepPid, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || sleepPid <= 0 {
		t.Fatalf("descendant pid %q: %v", line, err)
	}
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	if directChildState(cmd.Process.Pid) != childZombie {
		t.Fatalf("leader state = %v, want unreaped zombie", directChildState(cmd.Process.Pid))
	}
	descendantMu.Lock()
	stored := directChild[cmd.Process]
	var captured []procToken
	captured = append(captured, descendantIDs[cmd.Process]...)
	descendantMu.Unlock()
	if stored.pgid <= 0 {
		t.Fatal("launch process group was not captured")
	}
	var found bool
	for _, id := range captured {
		if id.pid == sleepPid && id.pgid == stored.pgid && platformCaptured(id) {
			found = true
		}
	}
	if !found {
		t.Fatal("zombie leader did not keep the launch group's descendant")
	}
	replacement := exec.Command("sleep", "30")
	if err := replacement.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = replacement.Process.Kill()
		_, _ = replacement.Process.Wait()
	})
	// The number is what a group list would return after reuse. The identity
	// read must not adopt it into this group.
	for _, id := range groupGenerations(stored.pgid) {
		if id.pid == replacement.Process.Pid {
			t.Fatalf("replacement %d was captured for group %d", id.pid, stored.pgid)
		}
	}
	if err := syscall.Kill(replacement.Process.Pid, 0); err != nil {
		t.Fatalf("replacement %d was signaled: %v", replacement.Process.Pid, err)
	}
	for _, id := range captured {
		if id.pid == sleepPid {
			_ = deliverSignal(id)
		}
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		// kill(pid, 0) succeeds for a zombie. An unreaped exit still counts
		// as terminated for this captured identity.
		if err := syscall.Kill(sleepPid, 0); err != nil || childAlreadyExited(sleepPid) {
			return
		}
		time.Sleep(10 * time.Millisecond)
	}
	t.Fatalf("descendant %d in the launch group was not terminated", sleepPid)
}

func TestStartWaitZombieAtCaptureKeepsLaunchGroup(t *testing.T) {
	cmd := exec.Command("sh", "-c", "sleep 60 & echo $!; exit 0")
	configureProcAttr(cmd)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	sleepPid, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || sleepPid <= 0 {
		t.Fatalf("descendant pid %q: %v", line, err)
	}
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	deadline := time.Now().Add(3 * time.Second)
	for directChildState(cmd.Process.Pid) != childZombie && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if directChildState(cmd.Process.Pid) != childZombie {
		t.Fatalf("leader state = %v, want unreaped zombie before capture", directChildState(cmd.Process.Pid))
	}
	// proc_info cannot describe the corpse. The launch group is still its pid.
	if err := afterProcessStart(cmd); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[cmd.Process]
		delete(descendantIDs, cmd.Process)
		direct := directChild[cmd.Process]
		delete(directChild, cmd.Process)
		delete(reapReady, cmd.Process)
		delete(killClaim, cmd.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	descendantMu.Lock()
	stored, ok := directChild[cmd.Process]
	descendantMu.Unlock()
	if !ok || stored.pgid != cmd.Process.Pid {
		t.Fatalf("launch group = %+v, want pgid %d", stored, cmd.Process.Pid)
	}
	noteExitedChild(cmd)
	descendantMu.Lock()
	var descendant procToken
	var found bool
	for _, id := range descendantIDs[cmd.Process] {
		if id.pid == sleepPid && id.pgid == stored.pgid {
			descendant = id
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("zombie leader dropped the launch group's descendant")
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, stdout)
		close(eof)
	}()
	_ = deliverSignal(descendant)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("stdout reader blocked; the captured descendant was not terminated")
	}
}

func TestStartWaitLeavingLaunchGroupDoesNotSnapshotNewMembers(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	script := "sleep 60 >&3 & exec 3>&-; echo $!; exec python3 -c 'import os,time; os.setpgid(0, " + strconv.Itoa(helper.Process.Pid) + "); time.sleep(30)'"
	cmd := exec.Command("sh", "-c", script)
	configureProcAttr(cmd)
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	cmd.ExtraFiles = []*os.File{writer}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	if err := afterProcessStart(cmd); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[cmd.Process]
		delete(descendantIDs, cmd.Process)
		direct := directChild[cmd.Process]
		delete(directChild, cmd.Process)
		delete(reapReady, cmd.Process)
		delete(killClaim, cmd.Process)
		delete(leftLaunchGroup, cmd.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	sleepPid, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || sleepPid <= 0 {
		t.Fatalf("descendant pid %q: %v", line, err)
	}
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	var sleepToken procToken
	var found bool
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		pgid, err := syscall.Getpgid(cmd.Process.Pid)
		if err != nil || pgid != cmd.Process.Pid {
			break
		}
		comm, _ := exec.Command("ps", "-p", strconv.Itoa(sleepPid), "-o", "comm=").Output()
		if strings.TrimSpace(string(comm)) != "sleep" {
			time.Sleep(5 * time.Millisecond)
			continue
		}
		snapshotDescendants(cmd)
		cur, ok := lookupProcIdentity(sleepPid)
		descendantMu.Lock()
		for _, id := range descendantIDs[cmd.Process] {
			if id.pid == sleepPid && ok && id.start == cur.start && (runtime.GOOS == "linux" || id.version == cur.version) {
				sleepToken = id
				found = true
			}
		}
		descendantMu.Unlock()
		if found {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}
	if !found {
		t.Fatal("descendant was not captured while the child owned the launch group")
	}
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		pgid, err := syscall.Getpgid(cmd.Process.Pid)
		if err == nil && pgid != cmd.Process.Pid {
			break
		}
		time.Sleep(15 * time.Millisecond)
	}
	pgid, err := syscall.Getpgid(cmd.Process.Pid)
	if err != nil || pgid == cmd.Process.Pid {
		t.Fatalf("direct child pgid = %d, err %v; want it to leave %d", pgid, err, cmd.Process.Pid)
	}
	unrelated := exec.Command("sleep", "30")
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true, Pgid: cmd.Process.Pid}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = unrelated.Process.Kill()
		_, _ = unrelated.Process.Wait()
	})
	snapshotDescendants(cmd)
	descendantMu.Lock()
	for _, id := range descendantIDs[cmd.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("unrelated pid %d in the old group was snapshotted", id.pid)
		}
	}
	descendantMu.Unlock()
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	_ = deliverSignal(sleepToken)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("stdout reader blocked; the launch-group descendant was not terminated")
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestStartWaitGroupChangedBeforeCaptureKeepsLaunchGroup(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	third := exec.Command("sleep", "30")
	third.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := third.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = third.Process.Kill()
		_, _ = third.Process.Wait()
	})
	flag := t.TempDir() + "/move"
	script := "sleep 60 >&3 & exec 3>&-; echo $!; exec python3 -c 'import os,time\nos.setpgid(0, " +
		strconv.Itoa(helper.Process.Pid) + ")\nwhile not os.path.exists(\"" + flag + "\"):\n time.sleep(0.02)\nos.setpgid(0, " +
		strconv.Itoa(third.Process.Pid) + ")\ntime.sleep(30)'"
	cmd := exec.Command("sh", "-c", script)
	configureProcAttr(cmd)
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	cmd.ExtraFiles = []*os.File{writer}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	sleepPid, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || sleepPid <= 0 {
		t.Fatalf("descendant pid %q: %v", line, err)
	}
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		pgid, err := syscall.Getpgid(cmd.Process.Pid)
		if err == nil && pgid == helper.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	pgid, err := syscall.Getpgid(cmd.Process.Pid)
	if err != nil || pgid != helper.Process.Pid {
		t.Fatalf("pgid before capture = %d, err %v; want helper %d", pgid, err, helper.Process.Pid)
	}
	if err := afterProcessStart(cmd); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[cmd.Process]
		delete(descendantIDs, cmd.Process)
		direct := directChild[cmd.Process]
		delete(directChild, cmd.Process)
		delete(reapReady, cmd.Process)
		delete(killClaim, cmd.Process)
		delete(leftLaunchGroup, cmd.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	descendantMu.Lock()
	stored := directChild[cmd.Process]
	descendantMu.Unlock()
	if stored.pgid != cmd.Process.Pid {
		t.Fatalf("stored group = %d, want launch group %d", stored.pgid, cmd.Process.Pid)
	}
	if err := os.WriteFile(flag, []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		pgid, err = syscall.Getpgid(cmd.Process.Pid)
		if err == nil && pgid == third.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	pgid, err = syscall.Getpgid(cmd.Process.Pid)
	if err != nil || pgid != third.Process.Pid {
		t.Fatalf("pgid before zombie snapshot = %d, err %v; want third %d", pgid, err, third.Process.Pid)
	}
	unrelated := exec.Command("sleep", "30")
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true, Pgid: third.Process.Pid}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = unrelated.Process.Kill()
		_, _ = unrelated.Process.Wait()
	})
	snapshotDescendants(cmd)
	descendantMu.Lock()
	for _, id := range descendantIDs[cmd.Process] {
		if id.pid == unrelated.Process.Pid || id.pgid == third.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("later group member %+v was snapshotted", id)
		}
	}
	still := directChild[cmd.Process].pgid
	descendantMu.Unlock()
	if still != cmd.Process.Pid {
		t.Fatalf("stored group changed to %d, want launch group %d", still, cmd.Process.Pid)
	}
}

func TestStartWaitLeaderLeavesBeforeMemberCapture(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	flag := t.TempDir() + "/leave"
	script := "sleep 60 >&3 & exec 3>&-; echo $!; exec python3 -c 'import os,time\nwhile not os.path.exists(\"" + flag + "\"):\n time.sleep(0.02)\nos.setpgid(0, " + strconv.Itoa(helper.Process.Pid) + ")\ntime.sleep(30)'"
	cmd := exec.Command("sh", "-c", script)
	configureProcAttr(cmd)
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	cmd.ExtraFiles = []*os.File{writer}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	if err := afterProcessStart(cmd); err != nil {
		t.Fatal(err)
	}
	var unrelated *exec.Cmd
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[cmd.Process]
		delete(descendantIDs, cmd.Process)
		direct := directChild[cmd.Process]
		delete(directChild, cmd.Process)
		delete(reapReady, cmd.Process)
		delete(killClaim, cmd.Process)
		delete(leftLaunchGroup, cmd.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
		if unrelated != nil && unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	sleepPid, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || sleepPid <= 0 {
		t.Fatalf("descendant pid %q: %v", line, err)
	}
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		comm, _ := exec.Command("ps", "-p", strconv.Itoa(sleepPid), "-o", "comm=").Output()
		sleepGroup, sleepErr := syscall.Getpgid(sleepPid)
		leaderGroup, leaderErr := syscall.Getpgid(cmd.Process.Pid)
		if strings.TrimSpace(string(comm)) == "sleep" && sleepErr == nil && leaderErr == nil &&
			sleepGroup == cmd.Process.Pid && leaderGroup == cmd.Process.Pid {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}
	sleepGroup, err := syscall.Getpgid(sleepPid)
	if err != nil || sleepGroup != cmd.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want launch group %d", sleepGroup, err, cmd.Process.Pid)
	}
	var hookErr string
	testAfterLaunchOwnership = func() {
		if err := os.WriteFile(flag, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			pgid, err := syscall.Getpgid(cmd.Process.Pid)
			if err == nil && pgid != cmd.Process.Pid {
				break
			}
			time.Sleep(10 * time.Millisecond)
		}
		pgid, err := syscall.Getpgid(cmd.Process.Pid)
		if err != nil || pgid == cmd.Process.Pid {
			hookErr = "leader did not leave the launch group before member capture"
			return
		}
		unrelated = exec.Command("sleep", "30")
		unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true, Pgid: cmd.Process.Pid}
		if err := unrelated.Start(); err != nil {
			hookErr = err.Error()
		}
	}
	t.Cleanup(func() { testAfterLaunchOwnership = nil })
	snapshotDescendants(cmd)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if unrelated == nil || unrelated.Process == nil {
		t.Fatal("unrelated process was not started in the capture gap")
	}
	descendantMu.Lock()
	var found bool
	for _, id := range descendantIDs[cmd.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("unrelated pid %d that entered after ownership was snapshotted", id.pid)
		}
		if id.pid == sleepPid && id.pgid == cmd.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant that stayed in the launch group was not captured")
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(cmd)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the launch-group descendant was not terminated")
	}
	if directChildState(cmd.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(cmd.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestRunStreamCancelTerminatesCapturedDescendant(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	errCh := make(chan error, 1)
	go func() {
		_, err := NewExecRunner().RunStream(ctx, CmdSpec{
			Program: "sh",
			Args:    []string{"-c", "sleep 60 & wait"},
			Timeout: -1,
		}, io.Discard, io.Discard)
		errCh <- err
	}()
	time.Sleep(150 * time.Millisecond)
	cancel()
	select {
	case err := <-errCh:
		if !errors.Is(err, context.Canceled) && !errors.Is(err, context.DeadlineExceeded) {
			t.Fatalf("RunStream = %v, want cancellation after the descendant is terminated", err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("RunStream blocked; the captured descendant was not terminated")
	}
}

func TestTimeoutUnknownProbeKillsOriginalProcess(t *testing.T) {
	prev := testDirectChildState
	testDirectChildState = func(int) (childState, bool) { return childUnknown, true }
	t.Cleanup(func() { testDirectChildState = prev })
	start := time.Now()
	_, err := NewExecRunner().Run(context.Background(), CmdSpec{
		Program: "sleep",
		Args:    []string{"30"},
		Timeout: 200 * time.Millisecond,
	})
	elapsed := time.Since(start)
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("got %v", err)
	}
	if elapsed > 2*time.Second {
		t.Fatalf("deadline waited past the kill: %v", elapsed)
	}
}

func TestStartWaitDropsDescendantSnapshot(t *testing.T) {
	started, err := NewExecRunner().Start(context.Background(), CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 60 & echo $!; exit 0"},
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
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		descendantMu.Lock()
		n := len(descendantIDs)
		descendantMu.Unlock()
		if n > 0 {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}
	descendantMu.Lock()
	before := len(descendantIDs)
	descendantMu.Unlock()
	if before == 0 {
		t.Fatal("descendant snapshot was not stored")
	}
	code, err := started.Wait()
	if err != nil || code != 0 {
		t.Fatalf("Wait = %d, %v; want exit 0", code, err)
	}
	descendantMu.Lock()
	after := len(descendantIDs)
	descendantMu.Unlock()
	if after != 0 {
		t.Fatalf("normal Wait kept %d descendant snapshot(s)", after)
	}
}

func TestStartWaitNoteExitedChildReturnsWhenUnknown(t *testing.T) {
	prev := testDirectChildState
	testDirectChildState = func(int) (childState, bool) { return childUnknown, true }
	t.Cleanup(func() { testDirectChildState = prev })
	cmd := exec.Command("sleep", "30")
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = cmd.Process.Kill()
		_, _ = cmd.Process.Wait()
	})
	done := make(chan struct{})
	go func() {
		noteExitedChild(cmd)
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(500 * time.Millisecond):
		t.Fatal("noteExitedChild did not return when the probe state is unknown")
	}
}
