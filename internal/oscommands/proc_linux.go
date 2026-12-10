//go:build linux

package oscommands

import "unsafe"

func directChildState(pid int) childState {
	// On 64-bit Linux the siginfo union is padded, so si_pid starts at 16.
	// On 32-bit it starts at 12. WNOWAIT is 0x1000000.
	pidAt := 12
	if unsafe.Sizeof(uintptr(0)) == 8 {
		pidAt = 16
	}
	return waitidState(pid, 0x1000000, pidAt)
}
