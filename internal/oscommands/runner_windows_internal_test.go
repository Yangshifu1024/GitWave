//go:build windows

package oscommands

import (
	"errors"
	"os/exec"
	"testing"
	"time"
)

// TestStartWaitPIDReuseAfterExit1DoesNotKillOtherProcess exits a child with
// code 1, lets Windows reuse that PID, and checks the original handle is not
// reported as a cancellation kill of the new process.
func TestStartWaitPIDReuseAfterExit1DoesNotKillOtherProcess(t *testing.T) {
	cmd := exec.Command("cmd", "/c", "exit 1")
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	pid := cmd.Process.Pid
	err := cmd.Wait()
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) || exitErr.ExitCode() != 1 {
		t.Fatalf("original wait = %v, want exit 1", err)
	}

	var decoy *exec.Cmd
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) && decoy == nil {
		c := exec.Command("cmd", "/c", "ping -n 30 127.0.0.1 >nul")
		if err := c.Start(); err != nil {
			continue
		}
		if c.Process.Pid == pid {
			decoy = c
			break
		}
		_ = c.Process.Kill()
		_, _ = c.Process.Wait()
	}
	if processStillRunning(cmd) {
		t.Fatal("exited handle looked like a live process")
	}
	if err := killProcessTree(cmd); err == nil {
		t.Fatal("kill of the exited handle reported success")
	}
	if decoy == nil {
		t.Skip("Windows did not reuse the PID")
	}
	t.Cleanup(func() {
		_ = decoy.Process.Kill()
		_, _ = decoy.Process.Wait()
	})

	if processStillRunning(cmd) {
		t.Fatal("reused PID looked like the original process handle")
	}
	// Start reports cancellation only when this kill succeeds. The original
	// handle has already exited 1, so success here would classify that exit
	// as cancellation and would have signaled the reused PID.
	if err := killProcessTree(cmd); err == nil {
		t.Fatal("kill of the exited handle reported success")
	}
	if !processStillRunning(decoy) {
		t.Fatal("PID reuse ended a different process")
	}
}
