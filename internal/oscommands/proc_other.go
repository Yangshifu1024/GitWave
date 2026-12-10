//go:build !unix && !windows

package oscommands

import (
	"context"
	"os/exec"
)

func configureProcAttr(_ *exec.Cmd) {}

func killProcessTree(cmd *exec.Cmd) {
	if cmd != nil && cmd.Process != nil {
		_ = cmd.Process.Kill()
	}
}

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
