//go:build darwin || linux

package oscommands

import (
	"syscall"
	"unsafe"
)

// waitidExited reports whether pid is an unreaped child that has already
// exited. wnowait and pidAt are the OS's WNOWAIT flag and si_pid offset.
func waitidExited(pid int, wnowait uintptr, pidAt int) bool {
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
		return true
	}
	if errno != 0 || pidAt < 0 || pidAt+4 > len(info) {
		return false
	}
	siPid := int32(info[pidAt]) |
		int32(info[pidAt+1])<<8 |
		int32(info[pidAt+2])<<16 |
		int32(info[pidAt+3])<<24
	return siPid != 0
}
