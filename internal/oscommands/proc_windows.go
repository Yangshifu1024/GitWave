//go:build windows

package oscommands

import (
	"errors"
	"os"
	"os/exec"
	"sync"
	"syscall"
)

const (
	createNoWindow  = 0x08000000
	createSuspended = 0x00000004
)

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{
		HideWindow:    true,
		CreationFlags: createNoWindow,
	}
}

// armSuspendedStart is used only for processes this package starts and then
// assigns to a job. ConfigureCmd must not leave a caller suspended.
func armSuspendedStart(cmd *exec.Cmd) {
	if cmd.SysProcAttr == nil {
		cmd.SysProcAttr = &syscall.SysProcAttr{}
	}
	cmd.SysProcAttr.CreationFlags |= createSuspended
}

var (
	jobMu sync.Mutex
	jobs  = map[*os.Process]syscall.Handle{}

	kernel32         = syscall.NewLazyDLL("kernel32.dll")
	ntdll            = syscall.NewLazyDLL("ntdll.dll")
	procCreateJob    = kernel32.NewProc("CreateJobObjectW")
	procAssignJob    = kernel32.NewProc("AssignProcessToJobObject")
	procTerminateJob = kernel32.NewProc("TerminateJobObject")
	procNtResume     = ntdll.NewProc("NtResumeProcess")
)

func afterProcessStart(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil {
		return errNoProcess
	}
	r, _, createErr := procCreateJob.Call(0, 0)
	if r == 0 {
		abandonUntracked(cmd)
		if createErr != nil {
			return createErr
		}
		return errors.New("oscommands: CreateJobObject failed")
	}
	job := syscall.Handle(r)
	var assignErr error
	assigned := false
	withErr := cmd.Process.WithHandle(func(handle uintptr) {
		res, _, err := procAssignJob.Call(uintptr(job), handle)
		if res == 0 {
			assignErr = err
			return
		}
		assigned = true
	})
	if withErr != nil || !assigned {
		_ = syscall.CloseHandle(job)
		abandonUntracked(cmd)
		if withErr != nil {
			return withErr
		}
		if assignErr != nil {
			return assignErr
		}
		return errors.New("oscommands: AssignProcessToJobObject failed")
	}
	jobMu.Lock()
	jobs[cmd.Process] = job
	jobMu.Unlock()
	if err := resumeProcess(cmd); err != nil {
		_ = cmd.Process.Kill()
		cleanupDescendants(cmd)
		_, _ = cmd.Process.Wait()
		return err
	}
	return nil
}

func abandonUntracked(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	_ = cmd.Process.Kill()
	_, _ = cmd.Process.Wait()
}

func resumeProcess(cmd *exec.Cmd) error {
	var status uintptr
	err := cmd.Process.WithHandle(func(handle uintptr) {
		status, _, _ = procNtResume.Call(handle)
	})
	if err != nil {
		return err
	}
	if int32(status) < 0 {
		return errors.New("oscommands: NtResumeProcess failed")
	}
	return nil
}

func noteExitedChild(*exec.Cmd) {}

func cleanupDescendants(cmd *exec.Cmd) {
	job, ok := takeJob(cmd)
	if !ok {
		return
	}
	// Job membership, not the direct child's PID. TerminateJobObject does
	// not choose the direct child's status once that process has exited or
	// been terminated through its own handle.
	_, _, _ = procTerminateJob.Call(uintptr(job), 1)
	_ = syscall.CloseHandle(job)
}

func releaseStartedProcess(cmd *exec.Cmd) {
	job, ok := takeJob(cmd)
	if !ok {
		return
	}
	_ = syscall.CloseHandle(job)
}

func takeJob(cmd *exec.Cmd) (syscall.Handle, bool) {
	if cmd == nil || cmd.Process == nil {
		return 0, false
	}
	jobMu.Lock()
	defer jobMu.Unlock()
	job, ok := jobs[cmd.Process]
	if ok {
		delete(jobs, cmd.Process)
	}
	return job, ok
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
	// The original handle decides the direct child. Descendant cleanup is
	// separate and must not change that result.
	direct := errProcessExited
	if processStillRunning(cmd) {
		if err := cmd.Process.Kill(); err != nil {
			if processStillRunning(cmd) {
				return err
			}
		} else {
			direct = nil
		}
	}
	cleanupDescendants(cmd)
	return direct
}

func cancellationKillClaimed(_ *exec.Cmd, killErr error) bool {
	return killErr == nil
}
