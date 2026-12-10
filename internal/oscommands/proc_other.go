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

func assignProcessJob(*exec.Cmd) processJob { return processJob{} }

func (*processJob) close() {}

func (*processJob) terminate(cmd *exec.Cmd) { killProcessTree(cmd) }
