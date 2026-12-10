//go:build !unix && !windows

package oscommands

import "os/exec"

func configureProcAttr(_ *exec.Cmd) {}

func killProcessTree(cmd *exec.Cmd) {
	if cmd != nil && cmd.Process != nil {
		_ = cmd.Process.Kill()
	}
}

type processJob struct{}

func startCommand(cmd *exec.Cmd) (processJob, error) {
	return processJob{}, cmd.Start()
}

func (*processJob) close() {}

func (*processJob) terminate(cmd *exec.Cmd) { killProcessTree(cmd) }
