//go:build unix

package oscommands

import (
	"context"
	"os/exec"
	"syscall"
)

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
}

func killProcessTree(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	pid := cmd.Process.Pid
	if pid > 0 {
		if err := syscall.Kill(-pid, syscall.SIGKILL); err == nil {
			return
		}
	}
	_ = cmd.Process.Kill()
}

// processJob is empty on Unix. The process group created by Setpgid still
// receives killProcessTree after the leader has exited. terminate signals
// that group at most once.
type processJob struct {
	terminated bool
}

func startCommand(ctx context.Context, cmd *exec.Cmd) (processJob, error) {
	if err := ctx.Err(); err != nil {
		return processJob{}, err
	}
	return processJob{}, cmd.Start()
}

func (*processJob) close() {}

func (j *processJob) terminate(cmd *exec.Cmd) {
	if j == nil || j.terminated {
		return
	}
	j.terminated = true
	killProcessTree(cmd)
}

func (*processJob) stdinFinished() <-chan struct{} { return stdinIdle }

func (*processJob) stdinCopyErr() error { return nil }
