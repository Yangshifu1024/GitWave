//go:build darwin

package oscommands

import (
	"syscall"
	"unsafe"
)

func groupMemberPIDs(pgid int) []int {
	var buf [1024]int32
	n, _, errno := syscall.Syscall6(
		syscall.SYS_PROC_INFO,
		1, // PROC_INFO_CALL_LISTPIDS
		2, // PROC_PGRP_ONLY
		uintptr(pgid),
		0,
		uintptr(unsafe.Pointer(&buf[0])),
		uintptr(len(buf)*4),
	)
	if errno != 0 || n == 0 {
		return nil
	}
	count := int(n) / 4
	if count > len(buf) {
		count = len(buf)
	}
	out := make([]int, 0, count)
	for i := 0; i < count; i++ {
		if buf[i] > 0 {
			out = append(out, int(buf[i]))
		}
	}
	return out
}

func lookupProcIdentity(pid int) (procToken, bool) {
	var raw [256]byte
	n, _, errno := syscall.Syscall6(
		syscall.SYS_PROC_INFO,
		2, // PROC_INFO_CALL_PIDINFO
		uintptr(pid),
		3, // PROC_PIDTBSDINFO
		0,
		uintptr(unsafe.Pointer(&raw[0])),
		uintptr(len(raw)),
	)
	if errno != 0 || n < 136 {
		return procToken{}, false
	}
	return procToken{
		pid:    int(uint32At(raw[12:])),
		pgid:   int(uint32At(raw[100:])),
		start:  uint64At(raw[120:]),
		start2: uint64At(raw[128:]),
	}, true
}

func uint32At(b []byte) uint32 {
	return uint32(b[0]) | uint32(b[1])<<8 | uint32(b[2])<<16 | uint32(b[3])<<24
}

func uint64At(b []byte) uint64 {
	return uint64(uint32At(b)) | uint64(uint32At(b[4:]))<<32
}

func directChildState(pid int) childState {
	// Darwin siginfo places si_pid at byte 12. WNOWAIT is 0x20.
	return waitidState(pid, 0x20, 12)
}
