//go:build linux

package oscommands

import (
	"bytes"
	"os"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"sync/atomic"
	"syscall"
	"time"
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
var testOnCapture func(int)

func groupMemberPIDs(pgid int) []int {
	clearGroupScanStopped()
	clearVerifiedMembers()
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
	// /proc pid entries are walked in ascending order. A pid is a member only
	// when ownership samples cover the read that matched it.
	sort.Ints(pids)
	// Watch the leader's own group while this scan runs. A thread can move
	// the process out and back between two samples; seeing it outside is the
	// evidence, not scheduler accounting.
	var lost atomic.Bool
	done := make(chan struct{})
	go watchLaunchLeader(pgid, &lost, done)
	defer func() {
		close(done)
		if lost.Load() {
			markGroupScanStopped()
		}
	}()
	var out []int
	leaderLost := false
	proven := false
	for _, pid := range pids {
		if leaderLost || lost.Load() {
			noteLeaderLost(&leaderLost)
			continue
		}
		if !launchLeaderOwns(pgid) {
			noteLeaderOutside(&leaderLost)
			continue
		}
		if proven && testAfterVerifiedMember != nil {
			hook := testAfterVerifiedMember
			testAfterVerifiedMember = nil
			hook()
		}
		if leaderLost || lost.Load() || !launchLeaderOwns(pgid) {
			noteLeaderLost(&leaderLost)
			continue
		}
		id, ok := lookupProcIdentity(pid)
		if !ok || id.pgid != pgid {
			continue
		}
		if lost.Load() || !launchLeaderOwns(pgid) {
			noteLeaderLost(&leaderLost)
			continue
		}
		token, captured := captureProcIdentity(pid)
		if lost.Load() || !launchLeaderOwns(pgid) || !captured || token.pid != pid || token.pgid != pgid {
			if lost.Load() || !launchLeaderOwns(pgid) {
				noteLeaderLost(&leaderLost)
			}
			closeProcIdentity(token)
			continue
		}
		addVerifiedMember(token)
		out = append(out, pid)
		proven = true
		if pid == pgid && testAfterLaunchLeaderEntry != nil {
			hook := testAfterLaunchLeaderEntry
			testAfterLaunchLeaderEntry = nil
			hook()
			if lost.Load() || !launchLeaderOwns(pgid) {
				noteLeaderLost(&leaderLost)
			}
			if testAfterLeaderAbsence != nil {
				rejoin := testAfterLeaderAbsence
				testAfterLeaderAbsence = nil
				rejoin()
			}
		}
	}
	return out
}

func watchLaunchLeader(pgid int, lost *atomic.Bool, done <-chan struct{}) {
	ticker := time.NewTicker(50 * time.Microsecond)
	defer ticker.Stop()
	for {
		if !launchLeaderOwns(pgid) {
			lost.Store(true)
			return
		}
		select {
		case <-done:
			return
		case <-ticker.C:
		}
	}
}

// noteLeaderLost sticks for later pids in this scan and for the next one.
// clearGroupScanStopped must not reopen the group; leftLaunchGroup does that.
func noteLeaderLost(leaderLost *bool) {
	*leaderLost = true
	markGroupScanStopped()
}

// noteLeaderOutside records a sample that saw the live leader outside the
// launch group.
func noteLeaderOutside(leaderLost *bool) {
	noteLeaderLost(leaderLost)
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
