//go:build windows

package oscommands

import (
	"os/exec"
	"strconv"
	"syscall"

	"golang.org/x/sys/windows"
)

const createNoWindow = 0x08000000

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{
		HideWindow:    true,
		CreationFlags: createNoWindow,
	}
}

func killProcessTree(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	pid := strconv.Itoa(cmd.Process.Pid)
	tk := exec.Command("taskkill", "/PID", pid, "/T", "/F")
	tk.SysProcAttr = &syscall.SysProcAttr{
		HideWindow:    true,
		CreationFlags: createNoWindow,
	}
	if err := tk.Run(); err == nil {
		return
	}
	_ = cmd.Process.Kill()
}

// processJob owns the direct child and descendants created after it is assigned.
// The job is not marked kill-on-close: closing it on the success path must
// leave detached descendants running. Cancel terminates the job explicitly,
// which still reaches those descendants after the direct child has exited.
type processJob struct {
	handle windows.Handle
}

func assignProcessJob(cmd *exec.Cmd) processJob {
	if cmd == nil || cmd.Process == nil {
		return processJob{}
	}
	job, err := windows.CreateJobObject(nil, nil)
	if err != nil {
		return processJob{}
	}
	proc, err := windows.OpenProcess(
		windows.PROCESS_SET_QUOTA|windows.PROCESS_TERMINATE,
		false,
		uint32(cmd.Process.Pid),
	)
	if err != nil {
		_ = windows.CloseHandle(job)
		return processJob{}
	}
	assignErr := windows.AssignProcessToJobObject(job, proc)
	_ = windows.CloseHandle(proc)
	if assignErr != nil {
		_ = windows.CloseHandle(job)
		return processJob{}
	}
	return processJob{handle: job}
}

func (j *processJob) close() {
	if j == nil || j.handle == 0 {
		return
	}
	_ = windows.CloseHandle(j.handle)
	j.handle = 0
}

func (j *processJob) terminate(cmd *exec.Cmd) {
	if j != nil && j.handle != 0 {
		_ = windows.TerminateJobObject(j.handle, 1)
		return
	}
	killProcessTree(cmd)
}
