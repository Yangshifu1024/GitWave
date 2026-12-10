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
	ids := descendantIDs[cmd.Process]
	delete(descendantIDs, cmd.Process)
	descendantMu.Unlock()
	for _, id := range ids {
		closeProcIdentity(id)
	}
}

func closeProcIdentity(id procToken) {
	// handle 0 is stdin. A captured pidfd is a new descriptor.
	if id.handle > 0 {
		_ = syscall.Close(id.handle)
	}
}

// procToken is a descendant's identity, captured while the direct child's
// process-group id still belongs to that child. pid is the number observed
// at capture. Delivery signals handle or version, not a pid re-checked later.
// handle is a pidfd, or -1 when the platform has no fd for the process.
type procToken struct {
	pid     int
	pgid    int
	start   uint64
	start2  uint64
	version uint32
	handle  int
}

var descendantMu sync.Mutex
var descendantIDs = map[*os.Process][]procToken{}

// testDirectChildState, when set, overrides the liveness probe.
var testDirectChildState func(pid int) (childState, bool)

// Referenced so a test can observe that cancellation does not signal a group.
var _ = testOnGroupSignal

// testAfterIdentityCheck, when set by a test, runs after a descendant's
// captured identity still matches and before delivery. It may replace the
// numeric pid. Delivery must keep signaling the identity captured earlier.
var testAfterIdentityCheck func(*procToken)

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
		id, ok := captureProcIdentity(pid)
		if !ok || id.pgid != leader {
			closeProcIdentity(id)
			continue
		}
		ids = append(ids, id)
	}
	descendantMu.Lock()
	var prev []procToken
	if len(ids) > 0 {
		prev = descendantIDs[cmd.Process]
		descendantIDs[cmd.Process] = ids
	}
	descendantMu.Unlock()
	for _, id := range prev {
		closeProcIdentity(id)
	}
}

func cleanupDescendants(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	descendantMu.Lock()
	ids := descendantIDs[cmd.Process]
	delete(descendantIDs, cmd.Process)
	descendantMu.Unlock()
	leader := cmd.Process.Pid
	for _, id := range ids {
		if id.pid <= 0 || id.pid == leader {
			closeProcIdentity(id)
			continue
		}
		// Skip a pid whose identity is already gone. The signal below still
		// names the identity captured at the snapshot, not this lookup.
		cur, ok := lookupProcIdentity(id.pid)
		if !ok || cur.pid != id.pid || cur.start != id.start || cur.start2 != id.start2 || cur.version != id.version {
			closeProcIdentity(cur)
			closeProcIdentity(id)
			continue
		}
		closeProcIdentity(cur)
		captured := id
		if testAfterIdentityCheck != nil {
			testAfterIdentityCheck(&id)
		}
		_ = deliverSignal(captured)
		closeProcIdentity(captured)
	}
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

// killDirectChild classifies from the delivery, not from Process.Kill.
// Process.Kill returns nil for a zombie, so that nil is not proof this call
// ended a live child. An unknown probe still terminates the original process.
func killDirectChild(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil {
		return errNoProcess
	}
	if testBeforeDirectSignal != nil {
		testBeforeDirectSignal(cmd)
	}
	state := observeChildState(cmd.Process.Pid)
	if state == childRunning && testAfterFinalProbe != nil {
		// The hook may signal the child. It does not choose the result.
		testAfterFinalProbe(cmd)
	}
	switch state {
	case childReaped:
		return errProcessExited
	case childUnknown:
		if err := cmd.Process.Kill(); err != nil {
			return err
		}
		// The probe could not see whether the child was alive. Nil is ambiguous.
		return errProcessExited
	default:
		// Running, or a signal landed after that observation. signalLiveChild
		// returns nil only when its own delivery ended a child that was still
		// alive. Process.Kill's nil on the failure path is not that proof.
		if err := signalLiveChild(cmd); err != nil {
			_ = cmd.Process.Kill()
			return errProcessExited
		}
		return nil
	}
}
