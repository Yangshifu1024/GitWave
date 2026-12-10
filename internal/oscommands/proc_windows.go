//go:build windows

package oscommands

import (
	"errors"
	"os/exec"
	"syscall"
)

const createNoWindow = 0x08000000

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{
		HideWindow:    true,
		CreationFlags: createNoWindow,
	}
}

func processStillRunning(cmd *exec.Cmd) bool {
	if cmd == nil || cmd.Process == nil {
		return false
	}
	// Use the handle CreateProcess returned to Start. Opening a new handle
	// by PID and closing it lets Windows reuse that number for another process.
	const stillActive = 259
	var running bool
	err := cmd.Process.WithHandle(func(handle uintptr) {
		var code uint32
		if e := syscall.GetExitCodeProcess(syscall.Handle(handle), &code); e != nil {
			return
		}
		running = code == stillActive
	})
	return err == nil && running
}

func endedByCancellationKill(waitErr error) bool {
	var exitErr *exec.ExitError
	if !errors.As(waitErr, &exitErr) || exitErr == nil {
		return false
	}
	// TerminateProcess records exit code 1, and so does a normal `exit 1`.
	// Returning true only identifies that recorded status. It is not proof
	// that a kill ended the process; the caller sets that from the kill of
	// this same handle.
	return exitErr.ExitCode() == 1
}

func killProcessTree(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil {
		return errNoProcess
	}
	// TerminateProcess on Start's handle. taskkill /PID runs after that
	// number can belong to a different process, so it is not used.
	if !processStillRunning(cmd) {
		return errProcessExited
	}
	return cmd.Process.Kill()
}
