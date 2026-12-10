//go:build darwin || linux

package oscommands

import (
	"syscall"
	"unsafe"
)

// waitidState reports whether pid is our child and, if so, whether it is
// still running. wnowait and pidAt are the OS's WNOWAIT flag and si_pid offset.
// ECHILD means the child was already reaped, so the number may be reused.
func waitidState(pid int, wnowait uintptr, pidAt int) childState {
	var info [128]byte
	const (
		pPID    = 1
		wNOHANG = 1
		wEXITED = 4
	)
	_, _, errno := syscall.Syscall6(
		syscall.SYS_WAITID,
		pPID,
		uintptr(pid),
		uintptr(unsafe.Pointer(&info[0])),
		wNOHANG|wEXITED|wnowait,
		0,
		0,
	)
	if errno == syscall.ECHILD {
		return childReaped
	}
	if errno != 0 || pidAt < 0 || pidAt+4 > len(info) {
		return childUnknown
	}
	siPid := int32(info[pidAt]) |
		int32(info[pidAt+1])<<8 |
		int32(info[pidAt+2])<<16 |
		int32(info[pidAt+3])<<24
	if siPid != 0 {
		return childZombie
	}
	return childRunning
}
