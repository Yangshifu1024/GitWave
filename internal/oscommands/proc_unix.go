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
	if cmd == nil || cmd.Process == nil {
		return
	}
	// Drop the snapshot. Do not signal the stored pids: that check has
	// already returned, and the numbers may have been recycled.
	descendantMu.Lock()
	delete(descendantIDs, cmd.Process)
	descendantMu.Unlock()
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

// killDirectChild classifies from the child's outcome. A child that is already
// dead is not signaled and is not our kill. An unknown probe still terminates
// the original process object, not a numeric pid.
func killDirectChild(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil {
		return errNoProcess
	}
	if testBeforeDirectSignal != nil {
		testBeforeDirectSignal(cmd)
	}
	if testAfterFinalProbe != nil {
		testAfterFinalProbe(cmd)
	}
	switch observeChildState(cmd.Process.Pid) {
	case childZombie, childReaped:
		return errProcessExited
	default:
		return cmd.Process.Kill()
	}
}
