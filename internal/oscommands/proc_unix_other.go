//go:build unix && !darwin && !linux

package oscommands

import "os/exec"

func directChildState(int) childState { return childUnknown }

func groupMemberPIDs(int) []int { return nil }

func lookupProcIdentity(int) (procToken, bool) { return procToken{}, false }

func captureProcIdentity(int) (procToken, bool) { return procToken{}, false }

func signalCapturedChild(procToken) error { return errProcessExited }

func deliverSignal(procToken) error { return errProcessExited }
