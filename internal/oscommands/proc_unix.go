//go:build unix

package oscommands

import (
	"errors"
	"os/exec"
	"syscall"
)

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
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
	pid := cmd.Process.Pid
	// kill(-pid) succeeds when any group member is signaled. A descendant
	// still in the group must not count as this kill ending the direct child.
	if childAlreadyExited(pid) {
		signalProcessGroup(pid)
		return errProcessExited
	}
	err := syscall.Kill(pid, syscall.SIGKILL)
	if err != nil {
		if childAlreadyExited(pid) {
			err = errProcessExited
		} else {
			err = cmd.Process.Kill()
		}
	}
	signalProcessGroup(pid)
	return err
}

// signalProcessGroup signals descendants in pid's group. A reaped pid may
// already have been reused, so a zombie is the only exited child we signal.
func signalProcessGroup(pid int) {
	if pid <= 0 {
		return
	}
	if childAlreadyExited(pid) {
		if err := syscall.Kill(pid, 0); err != nil {
			return
		}
	}
	_ = syscall.Kill(-pid, syscall.SIGKILL)
}
