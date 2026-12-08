//go:build !unix && !windows

package oscommands

import "os/exec"

func configureProcAttr(_ *exec.Cmd) {}

func killProcessTree(cmd *exec.Cmd) {
	if cmd != nil && cmd.Process != nil {
		_ = cmd.Process.Kill()
	}
}
