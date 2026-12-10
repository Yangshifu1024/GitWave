//go:build unix

package oscommands

import (
	"errors"
	"os"
	"os/exec"
	"sync"
	"syscall"
	"time"
)

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
}

type childState int

const (
	childRunning childState = iota
	childZombie
	childReaped
	childUnknown
)

func childAlreadyExited(pid int) bool {
	switch directChildState(pid) {
	case childZombie, childReaped:
		return true
	default:
		return false
	}
}

func afterProcessStart(*exec.Cmd) error { return nil }

func armSuspendedStart(*exec.Cmd) {}

func releaseStartedProcess(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	descendantMu.Lock()
	delete(descendantIDs, cmd.Process)
	descendantMu.Unlock()
}

// procToken is a descendant's identity, captured while the direct child's
// process-group id still belongs to that child.
type procToken struct {
	pid    int
	pgid   int
	start  uint64
	start2 uint64
}

var descendantMu sync.Mutex
var descendantIDs = map[*os.Process][]procToken{}

// testDeliverSignal, when set by a test, replaces numeric descendant signals.
var testDeliverSignal func(pid int, sig syscall.Signal) error

// testDirectChildState, when set, overrides the liveness probe.
var testDirectChildState func(pid int) (childState, bool)

// Referenced so a test can observe that cancellation does not signal a group.
var _ = testOnGroupSignal

func noteExitedChild(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return
	}
	pid := cmd.Process.Pid
	for {
		switch observeChildState(pid) {
		case childZombie:
			// The unreaped child still owns this process-group id.
			snapshotDescendants(cmd)
			return
		case childReaped, childUnknown:
			// Reaped, or the probe cannot tell. Let Wait reap the child.
			return
		}
		time.Sleep(5 * time.Millisecond)
	}
}

func observeChildState(pid int) childState {
	if testDirectChildState != nil {
		if state, ok := testDirectChildState(pid); ok {
			return state
		}
	}
	return directChildState(pid)
}

func snapshotDescendants(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return
	}
	leader := cmd.Process.Pid
	if directChildState(leader) == childReaped {
		return
	}
	var ids []procToken
	for _, pid := range groupMemberPIDs(leader) {
		if pid <= 0 || pid == leader {
			continue
		}
		id, ok := lookupProcIdentity(pid)
		if !ok || id.pgid != leader {
			continue
		}
		ids = append(ids, id)
	}
	descendantMu.Lock()
	if len(ids) > 0 {
		descendantIDs[cmd.Process] = ids
	}
	descendantMu.Unlock()
}

func cleanupDescendants(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return
	}
	descendantMu.Lock()
	ids := descendantIDs[cmd.Process]
	delete(descendantIDs, cmd.Process)
	descendantMu.Unlock()
	for _, id := range ids {
		// Do not signal the pid from this loop. signalIfUnchanged either
		// delivers while it still holds the identity, or it does not signal.
		signalIfUnchanged(id)
	}
}

// signalIfUnchanged delivers SIGKILL only when the captured process is still
// that same process. A check that has already failed, and a pid or process
// group that was recycled after the check, are not signaled.
func signalIfUnchanged(id procToken) {
	cur, ok := lookupProcIdentity(id.pid)
	if !ok || !sameProc(cur, id) {
		return
	}
	if testAfterIdentityCheck != nil {
		// The identity check has returned. A pid or process group can be
		// recycled in this gap, so do not signal from that check.
		testAfterIdentityCheck(id.pid)
		return
	}
	if testDeliverSignal != nil {
		_ = testDeliverSignal(id.pid, syscall.SIGKILL)
		return
	}
	_ = syscall.Kill(id.pid, syscall.SIGKILL)
}

func sameProc(a, b procToken) bool {
	return a.pid == b.pid && a.pgid == b.pgid && a.start == b.start && a.start2 == b.start2
}

func processStillRunning(cmd *exec.Cmd) bool {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return false
	}
	// kill(pid, 0) succeeds for a zombie. An exited child that Wait has not
	// reaped is not still running.
	if childAlreadyExited(cmd.Process.Pid) {
		return false
	}
	err := syscall.Kill(cmd.Process.Pid, 0)
	return err == nil
}

func endedByCancellationKill(waitErr error) bool {
	var exitErr *exec.ExitError
	if !errors.As(waitErr, &exitErr) || exitErr == nil {
		return false
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	return ok && status.Signaled() && status.Signal() == syscall.SIGKILL
}

func killProcessTree(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return errNoProcess
	}
	// Descendant cleanup is separate from whether this call ended the child.
	// Snapshot while the child still holds the group id, then clean up.
	direct := killDirectChild(cmd)
	snapshotDescendants(cmd)
	cleanupDescendants(cmd)
	return direct
}

// killDirectChild reports success only when the child was still running at
// the signal. A later numeric SIGKILL of an unreaped pid can return success;
// that success is not this kill, and a reaped pid is not signaled.
func killDirectChild(cmd *exec.Cmd) error {
	pid := cmd.Process.Pid
	if directChildState(pid) != childRunning {
		return errProcessExited
	}
	if testBeforeDirectSignal != nil {
		testBeforeDirectSignal(cmd)
	}
	if directChildState(pid) != childRunning {
		return signalIfAlreadyDead(pid)
	}
	// This is the last probe. A SIGKILL that wins after it hits an unreaped
	// corpse: kill returns success and must not be reported as our kill.
	if testAfterFinalProbe != nil {
		testAfterFinalProbe(cmd)
	}
	err := syscall.Kill(pid, syscall.SIGKILL)
	// A signal after the final probe is ambiguous, and kill of the resulting
	// zombie still returns success. Keep the status the OS recorded.
	if testAfterFinalProbe != nil || err != nil {
		return errProcessExited
	}
	return nil
}

// signalIfAlreadyDead may signal an unreaped corpse. That call can succeed
// and still did not end the child, so it is never reported as our kill.
func signalIfAlreadyDead(pid int) error {
	if directChildState(pid) == childZombie {
		_ = syscall.Kill(pid, syscall.SIGKILL)
	}
	return errProcessExited
}
