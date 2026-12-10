//go:build linux

package oscommands

import (
	"bytes"
	"os"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"unsafe"
)

// testAfterLaunchLeaderEntry runs after the launch leader's /proc entry has
// been accepted and before later pids in that scan are read. Production leaves it nil.
var testAfterLaunchLeaderEntry func()

// testAfterVerifiedMember runs after a member is captured while the leader still
// owns the group, before the next pid is read. Production leaves it nil.
var testAfterVerifiedMember func()

// testAfterLeaderAbsence runs after a sample has seen the leader outside the
// launch group. A rejoin here does not make later pids members. Production leaves it nil.
var testAfterLeaderAbsence func()

// testOnCapture counts identity opens. It does not decide membership.
// After it returns, ownership is latched lost even if the leader has rejoined.
var testOnCapture func(int)

// scanHookLatched is set when a scheduling hook returns. Two later samples
// that both see the leader back do not admit a pid read in that gap.
var scanHookLatched bool

func latchScheduledDeparture(leaderLost *bool) {
	scanHookLatched = true
	if leaderLost != nil {
		*leaderLost = true
	}
	markGroupScanStopped()
}

func groupMemberPIDs(pgid int) []int {
	clearGroupScanStopped()
	clearVerifiedMembers()
	scanHookLatched = false
	if pgid <= 0 {
		return nil
	}
	entries, err := os.ReadDir("/proc")
	if err != nil {
		return nil
	}
	pids := make([]int, 0, len(entries))
	for _, entry := range entries {
		pid, err := strconv.Atoi(entry.Name())
		if err != nil || pid <= 0 {
			continue
		}
		pids = append(pids, pid)
	}
	// /proc pid entries are walked in ascending order. Ownership lost during
	// the scan stays lost: a later rejoin does not admit pids read after that.
	sort.Ints(pids)
	var out []int
	leaderLost := false
	for _, pid := range pids {
		if leaderLost || scanHookLatched {
			leaderLost = true
			continue
		}
		// Sample before the read. Absence here rejects this pid and every later one.
		if !noteLeaderOwnership(pgid, &leaderLost) {
			continue
		}
		id, ok := lookupProcIdentity(pid)
		// Accept the candidate only if the leader still owns the group, and
		// not if any earlier sample in this scan saw the leader gone.
		if !noteLeaderOwnership(pgid, &leaderLost) {
			continue
		}
		if !ok || id.pgid != pgid {
			continue
		}
		// This pid was matched before capture. A hook inside capture can move
		// the leader out and back; that does not erase a match made before it,
		// and it does reject every pid read afterward.
		token, captured := captureProcIdentity(pid)
		if scanHookLatched {
			leaderLost = true
		}
		if captured && token.pid == pid && token.pgid == pgid {
			addVerifiedMember(token)
			out = append(out, pid)
		} else {
			closeProcIdentity(token)
		}
		if testAfterVerifiedMember != nil {
			hook := testAfterVerifiedMember
			testAfterVerifiedMember = nil
			hook()
			latchScheduledDeparture(&leaderLost)
		}
		if pid == pgid && testAfterLaunchLeaderEntry != nil {
			hook := testAfterLaunchLeaderEntry
			testAfterLaunchLeaderEntry = nil
			hook()
			latchScheduledDeparture(&leaderLost)
			// The leader may already have rejoined. That sample is still a loss.
			_ = noteLeaderOwnership(pgid, &leaderLost)
			if testAfterLeaderAbsence != nil {
				rejoin := testAfterLeaderAbsence
				testAfterLeaderAbsence = nil
				rejoin()
			}
		}
		if !noteLeaderOwnership(pgid, &leaderLost) {
			continue
		}
	}
	return out
}

// noteLeaderOwnership latches the first time the leader is outside the group,
// and after a scheduling hook even when the leader has already rejoined.
func noteLeaderOwnership(pgid int, leaderLost *bool) bool {
	if *leaderLost || scanHookLatched || !launchLeaderOwns(pgid) {
		*leaderLost = true
		markGroupScanStopped()
		return false
	}
	return true
}

func launchLeaderOwns(pgid int) bool {
	id, ok := lookupProcIdentity(pgid)
	return ok && id.pid == pgid && id.pgid == pgid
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
	if testOnCapture != nil {
		testOnCapture(pid)
		// A leave and rejoin inside this hook is still a departure. The next
		// ownership sample must not succeed merely because the leader is back.
		scanHookLatched = true
		markGroupScanStopped()
	}
	fd, err := pidfdOpen(pid)
	if err != nil {
		return procToken{}, false
	}
	// waitid on this pidfd, not the fdinfo Pid line, says whether the target
	// is still live. It must be live both before and after the group read.
	if pidfdExited(fd) {
		_ = syscall.Close(fd)
		return procToken{}, false
	}
	id, ok := lookupProcIdentity(pid)
	if !ok || id.pid != pid || pidfdExited(fd) {
		_ = syscall.Close(fd)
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
	if errno == syscall.ECHILD {
		// A grandchild is not waitable. ECHILD is not exit readiness.
		// The pidfd is live when poll does not report exit.
		return pidfdPollExited(fd)
	}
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

func pidfdPollExited(fd int) bool {
	// pollfd is not exported by syscall on Linux. POLLIN is 1, POLLERR 8,
	// POLLHUP 0x10, POLLNVAL 0x20. A zero timespec makes ppoll return now.
	var pfd struct {
		fd      int32
		events  int16
		revents int16
	}
	pfd.fd = int32(fd)
	pfd.events = 1
	const ready = 1 | 8 | 0x10 | 0x20
	var ts syscall.Timespec
	for i := 0; i < 3; i++ {
		n, _, errno := syscall.Syscall6(
			syscall.SYS_PPOLL,
			uintptr(unsafe.Pointer(&pfd)),
			1,
			uintptr(unsafe.Pointer(&ts)),
			0,
			0,
			0,
		)
		if errno == syscall.EINTR {
			continue
		}
		if errno != 0 {
			return true
		}
		if n == 0 {
			return false
		}
		return pfd.revents&ready != 0
	}
	return false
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
