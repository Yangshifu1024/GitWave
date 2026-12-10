//go:build linux

package oscommands

import (
	"bytes"
	"os"
	"os/exec"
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
	id, ok := lookupProcIdentity(pid)
	if !ok {
		return procToken{}, false
	}
	fd, err := pidfdOpen(pid)
	if err != nil {
		return procToken{}, false
	}
	id.handle = fd
	return id, true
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

func signalLiveChild(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return errProcessExited
	}
	// kill(2) returns success for a zombie. Attaching fails with ESRCH once
	// the child is a corpse, and it stops a child that is still alive.
	// Wait is blocked on exit, so the attach stop is not the status it reads.
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	pid := cmd.Process.Pid
	if err := syscall.PtraceAttach(pid); err != nil {
		return err
	}
	err := cmd.Process.Kill()
	_ = syscall.PtraceDetach(pid)
	if err != nil {
		return err
	}
	return nil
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
