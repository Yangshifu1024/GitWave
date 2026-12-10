//go:build darwin

package oscommands

func childAlreadyExited(pid int) bool {
	// Darwin siginfo places si_pid at byte 12. WNOWAIT is 0x20.
	return waitidExited(pid, 0x20, 12)
}
