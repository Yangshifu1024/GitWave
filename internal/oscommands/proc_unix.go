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

func afterProcessStart(*exec.Cmd) {}

func releaseStartedProcess(*exec.Cmd) {}

func cleanupDescendants(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return
	}
	signalProcessGroup(cmd.Process.Pid)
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
	direct := killDirectChild(cmd)
	cleanupDescendants(cmd)
	return direct
}

// killDirectChild reports success only when this signal ends a child that is
// still alive. kill of an unreaped zombie returns success without changing
// the status the OS already recorded. A reaped pid is not signaled.
func killDirectChild(cmd *exec.Cmd) error {
	pid := cmd.Process.Pid
	if childAlreadyExited(pid) {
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
		if childAlreadyExited(pid) {
			return errProcessExited
		}
		return cmd.Process.Kill()
	}
	return nil
}

// signalProcessGroup signals descendants. It is not proof that the direct
// child was killed. A reaped pid is signaled only while that number is free,
// so a recycled pid is never used.
func signalProcessGroup(pid int) {
	if pid <= 0 {
		return
	}
	switch directChildState(pid) {
	case childRunning, childZombie:
		_ = syscall.Kill(-pid, syscall.SIGKILL)
	case childReaped:
		if err := syscall.Kill(pid, 0); errors.Is(err, syscall.ESRCH) {
			_ = syscall.Kill(-pid, syscall.SIGKILL)
		}
	default:
		_ = syscall.Kill(-pid, syscall.SIGKILL)
	}
}
