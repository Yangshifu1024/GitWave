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
	prevWait := testBeforeProcessWait
	testBeforeProcessWait = func() { <-release }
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
		testBeforeProcessWait = prevWait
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
	prevWait := testBeforeProcessWait
	testBeforeProcessWait = func() { <-release }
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
		testBeforeProcessWait = prevWait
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
	// After the identity matches, point the numeric pid at the replacement.
	// Delivery must signal the captured identity, not that later number.
	var checkMu sync.Mutex
	compared := 0
	prevCheck := testAfterIdentityCheck
	testAfterIdentityCheck = func(id *procToken) {
		checkMu.Lock()
		compared++
		checkMu.Unlock()
		id.pid = replacement.Process.Pid
	}
	t.Cleanup(func() { testAfterIdentityCheck = prevCheck })
	cancel()
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if err := syscall.Kill(sleepPid, 0); err != nil {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	checkMu.Lock()
	n := compared
	checkMu.Unlock()
	if n == 0 {
		t.Fatal("identity comparison did not run")
	}
	if err := syscall.Kill(replacement.Process.Pid, 0); err != nil {
		t.Fatalf("replacement pid %d was signaled: %v", replacement.Process.Pid, err)
	}
	if err := syscall.Kill(sleepPid, 0); err == nil {
		t.Fatalf("captured descendant %d was not terminated", sleepPid)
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
