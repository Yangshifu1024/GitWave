//go:build !unix && !windows

package oscommands

import "os/exec"

func configureProcAttr(_ *exec.Cmd) {}

func afterProcessStart(*exec.Cmd) error { return nil }

func armSuspendedStart(*exec.Cmd) {}

func noteExitedChild(*exec.Cmd) {}

func releaseStartedProcess(*exec.Cmd) {}

func cleanupDescendants(*exec.Cmd) {}

func processStillRunning(cmd *exec.Cmd) bool {
	return cmd != nil && cmd.Process != nil && cmd.Process.Pid > 0
}

func endedByCancellationKill(error) bool { return false }

func killProcessTree(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil {
		return errNoProcess
	}
	return cmd.Process.Kill()
}

func cancellationKillClaimed(_ *exec.Cmd, killErr error) bool {
	return killErr == nil
}
