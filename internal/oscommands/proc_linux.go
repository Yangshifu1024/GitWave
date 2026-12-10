//go:build linux

package oscommands

import (
	"bytes"
	"os"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"unsafe"
)

func groupMemberPIDs(pgid int) []int {
	entries, err := os.ReadDir("/proc")
	if err != nil {
		return nil
	}
	var out []int
	for _, entry := range entries {
		pid, err := strconv.Atoi(entry.Name())
		if err != nil || pid <= 0 {
			continue
		}
		id, ok := lookupProcIdentity(pid)
		if ok && id.pgid == pgid {
			out = append(out, pid)
		}
	}
	return out
}

func lookupProcIdentity(pid int) (procToken, bool) {
	raw, err := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/stat")
	if err != nil {
		return procToken{}, false
	}
	end := bytes.LastIndexByte(raw, ')')
	if end < 0 || end+2 >= len(raw) {
		return procToken{}, false
	}
	fields := strings.Fields(string(raw[end+2:]))
	// After comm: state, ppid, pgrp, ..., starttime is field 20.
	if len(fields) < 20 {
		return procToken{}, false
	}
	pgrp, err := strconv.Atoi(fields[2])
	if err != nil {
		return procToken{}, false
	}
	start, err := strconv.ParseUint(fields[19], 10, 64)
	if err != nil {
		return procToken{}, false
	}
	return procToken{pid: pid, pgid: pgrp, start: start, handle: -1}, true
}

func captureProcIdentity(pid int) (procToken, bool) {
	fd, err := pidfdOpen(pid)
	if err != nil {
		return procToken{}, false
	}
	// The pidfd has to stay live across the metadata read. Matching /proc
	// start times is not that check, and a replacement descriptor is not kept.
	live, ok := pidfdLivePID(fd)
	if !ok || live != pid {
		_ = syscall.Close(fd)
		return procToken{}, false
	}
	id, ok := lookupProcIdentity(live)
	if !ok || id.pid != live {
		_ = syscall.Close(fd)
		return procToken{}, false
	}
	again, ok := pidfdLivePID(fd)
	if !ok || again != live {
		_ = syscall.Close(fd)
		return procToken{}, false
	}
	id.handle = fd
	return id, true
}

func pidfdLivePID(fd int) (int, bool) {
	raw, err := os.ReadFile("/proc/self/fdinfo/" + strconv.Itoa(fd))
	if err != nil {
		return 0, false
	}
	for _, line := range strings.Split(string(raw), "\n") {
		if !strings.HasPrefix(line, "Pid:") {
			continue
		}
		fields := strings.Fields(line)
		if len(fields) != 2 {
			return 0, false
		}
		pid, err := strconv.Atoi(fields[1])
		if err != nil || pid <= 0 {
			return 0, false
		}
		return pid, true
	}
	return 0, false
}

func pidfdNumbers() (open, send uintptr, ok bool) {
	switch runtime.GOARCH {
	case "386", "amd64", "arm", "arm64", "loong64", "ppc", "ppc64", "ppc64le", "riscv64", "s390x", "sparc64":
		return 434, 424, true // pidfd_open, pidfd_send_signal
	case "mips", "mipsle":
		return 4434, 4424, true
	case "mips64", "mips64le":
		return 5434, 5424, true
	default:
		return 0, 0, false
	}
}

func pidfdOpen(pid int) (int, error) {
	open, _, ok := pidfdNumbers()
	if !ok || pid <= 0 {
		return -1, errProcessExited
	}
	fd, _, errno := syscall.Syscall(open, uintptr(pid), 0, 0)
	if errno != 0 {
		return -1, errno
	}
	if int(fd) <= 0 {
		return -1, errProcessExited
	}
	return int(fd), nil
}

func signalCapturedChild(id procToken) error {
	// pidfd_send_signal returns success for a zombie. An exited pidfd is not
	// proof this call ended a live child, and it does not name a reused pid.
	if pidfdExited(id.handle) {
		return errProcessExited
	}
	return deliverSignal(id)
}

func pidfdExited(fd int) bool {
	if fd <= 0 {
		return true
	}
	var info [128]byte
	const (
		pPIDFD  = 3
		wNOHANG = 1
		wEXITED = 4
		wNOWAIT = 0x1000000
	)
	_, _, errno := syscall.Syscall6(
		syscall.SYS_WAITID,
		pPIDFD,
		uintptr(fd),
		uintptr(unsafe.Pointer(&info[0])),
		wNOHANG|wEXITED|wNOWAIT,
		0,
		0,
	)
	if errno != 0 {
		return true
	}
	pidAt := 12
	if unsafe.Sizeof(uintptr(0)) == 8 {
		pidAt = 16
	}
	if pidAt+4 > len(info) {
		return true
	}
	siPid := int32(info[pidAt]) | int32(info[pidAt+1])<<8 | int32(info[pidAt+2])<<16 | int32(info[pidAt+3])<<24
	return siPid != 0
}

func deliverSignal(id procToken) error {
	if id.handle <= 0 {
		return errProcessExited
	}
	_, send, ok := pidfdNumbers()
	if !ok {
		return errProcessExited
	}
	_, _, errno := syscall.Syscall6(send, uintptr(id.handle), uintptr(syscall.SIGKILL), 0, 0, 0, 0)
	if errno != 0 {
		return errno
	}
	return nil
}

func directChildState(pid int) childState {
	// On 64-bit Linux the siginfo union is padded, so si_pid starts at 16.
	// On 32-bit it starts at 12. WNOWAIT is 0x1000000.
	pidAt := 12
	if unsafe.Sizeof(uintptr(0)) == 8 {
		pidAt = 16
	}
	return waitidState(pid, 0x1000000, pidAt)
}
