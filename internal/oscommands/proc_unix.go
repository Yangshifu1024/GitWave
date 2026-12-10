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

func releaseStartedProcess(*exec.Cmd) {}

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

func noteExitedChild(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return
	}
	pid := cmd.Process.Pid
	for {
		switch directChildState(pid) {
		case childZombie:
			// The unreaped child still owns this process-group id.
			snapshotDescendants(cmd)
			return
		case childReaped:
			return
		}
		time.Sleep(5 * time.Millisecond)
	}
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
		cur, ok := lookupProcIdentity(id.pid)
		if !ok || cur.pgid != id.pgid || cur.start != id.start || cur.start2 != id.start2 {
			continue
		}
		_ = syscall.Kill(id.pid, syscall.SIGKILL)
	}
	// The group id is usable only while this child still holds it.
	switch directChildState(cmd.Process.Pid) {
	case childRunning, childZombie:
		if testOnGroupSignal != nil {
			testOnGroupSignal(cmd.Process.Pid)
		}
		_ = syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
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
	switch directChildState(pid) {
	case childZombie:
		_ = syscall.Kill(pid, syscall.SIGKILL)
		return errProcessExited
	case childReaped:
		return errProcessExited
	}
	err := syscall.Kill(pid, syscall.SIGKILL)
	if err != nil {
		return errProcessExited
	}
	if directChildState(pid) == childReaped {
		return errProcessExited
	}
	return nil
}
