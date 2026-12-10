//go:build darwin

package oscommands

import (
	"os/exec"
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
	version, ok := procVersion(pid)
	if !ok {
		return procToken{}, false
	}
	return procToken{
		pid:     int(uint32At(raw[12:])),
		pgid:    int(uint32At(raw[100:])),
		start:   uint64At(raw[120:]),
		start2:  uint64At(raw[128:]),
		version: version,
		handle:  -1,
	}, true
}

func captureProcIdentity(pid int) (procToken, bool) {
	return lookupProcIdentity(pid)
}

// procVersion reads the pid version. A recycled pid gets a new version, so
// the signal syscall can refuse the new process.
func procVersion(pid int) (uint32, bool) {
	var raw [64]byte
	n, _, errno := syscall.Syscall6(
		syscall.SYS_PROC_INFO,
		2, // PROC_INFO_CALL_PIDINFO
		uintptr(pid),
		17, // PROC_PIDUNIQIDENTIFIERINFO
		0,
		uintptr(unsafe.Pointer(&raw[0])),
		56,
	)
	if errno != 0 || n < 36 {
		return 0, false
	}
	// proc_uniqidentifierinfo: uuid[16], uniqueid, parent uniqueid, then
	// p_idversion at byte 32.
	return uint32At(raw[32:]), true
}

// signalAudit delivers sig to the process named by pid and its pid version.
// The kernel rejects the call when that version no longer owns the pid, and
// it returns ESRCH for a zombie. kill(2) returns success for both.
func signalAudit(pid int, version uint32, sig syscall.Signal) error {
	if pid <= 0 || version == 0 {
		return errProcessExited
	}
	var token [8]uint32
	token[5] = uint32(pid)
	token[7] = version
	_, _, errno := syscall.Syscall6(
		syscall.SYS_PROC_INFO,
		0x11, // PROC_INFO_CALL_SIGNAL_AUDITTOKEN
		0,
		uintptr(sig),
		0,
		uintptr(unsafe.Pointer(&token[0])),
		unsafe.Sizeof(token),
	)
	if errno != 0 {
		return errno
	}
	return nil
}

func signalLiveChild(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return errProcessExited
	}
	id, ok := lookupProcIdentity(cmd.Process.Pid)
	if !ok {
		return errProcessExited
	}
	return signalAudit(id.pid, id.version, syscall.SIGKILL)
}

func deliverSignal(id procToken) error {
	return signalAudit(id.pid, id.version, syscall.SIGKILL)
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
