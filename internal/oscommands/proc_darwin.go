//go:build darwin

package oscommands

func directChildState(pid int) childState {
	// Darwin siginfo places si_pid at byte 12. WNOWAIT is 0x20.
	return waitidState(pid, 0x20, 12)
}
