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
var testOnCapture func(int)

// leaderSample is one observation of whether the leader still owns pgid and
// how far every thread has executed. A changed run count or tid set means
// some thread ran between samples, so a group read in that gap is not covered.
type leaderSample struct {
	owns     bool
	activity uint64
	tids     string
	have     bool
}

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
	var out []int
	leaderLost := false
	var covered leaderSample
	haveCovered := false
	for _, pid := range pids {
		if leaderLost {
			continue
		}
		before := sampleLeader(pgid)
		if !before.owns {
			noteLeaderOutside(&leaderLost)
			continue
		}
		ranHook := false
		if haveCovered && testAfterVerifiedMember != nil {
			hook := testAfterVerifiedMember
			testAfterVerifiedMember = nil
			hook()
			ranHook = true
		}
		id, ok := lookupProcIdentity(pid)
		if !ok || id.pgid != pgid {
			if ranHook {
				noteLeaderAfterSchedule(pgid, &leaderLost, before)
			}
			continue
		}
		// Joined during the gap since the last covered sample: some thread
		// ran setpgid out and back before this read. Not a member.
		if haveCovered && activityChanged(covered, before) {
			noteLeaderLost(&leaderLost)
			continue
		}
		token, captured := captureProcIdentity(pid)
		after := sampleLeader(pgid)
		if !after.owns {
			noteLeaderOutside(&leaderLost)
			closeProcIdentity(token)
			continue
		}
		if activityChanged(before, after) || !captured || token.pid != pid || token.pgid != pgid {
			if activityChanged(before, after) {
				noteLeaderLost(&leaderLost)
			}
			closeProcIdentity(token)
			continue
		}
		addVerifiedMember(token)
		out = append(out, pid)
		covered = after
		haveCovered = true
		if pid == pgid && testAfterLaunchLeaderEntry != nil {
			hook := testAfterLaunchLeaderEntry
			testAfterLaunchLeaderEntry = nil
			hook()
			noteLeaderAfterSchedule(pgid, &leaderLost, covered)
			if testAfterLeaderAbsence != nil {
				rejoin := testAfterLeaderAbsence
				testAfterLeaderAbsence = nil
				rejoin()
			}
		}
	}
	return out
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

// noteLeaderAfterSchedule samples once a scheduling hook has returned.
// Seeing the leader outside, or a run count or tid set that moved, latches
// the loss. The hook's return itself is not that evidence.
func noteLeaderAfterSchedule(pgid int, leaderLost *bool, covered leaderSample) {
	post := sampleLeader(pgid)
	if !post.owns {
		noteLeaderOutside(leaderLost)
		return
	}
	if activityChanged(covered, post) {
		noteLeaderLost(leaderLost)
	}
}

func activityChanged(a, b leaderSample) bool {
	if !a.have || !b.have {
		return true
	}
	return a.activity != b.activity || a.tids != b.tids
}

func sampleLeader(pgid int) leaderSample {
	owns := launchLeaderOwns(pgid)
	activity, tids, have := threadGroupRunCount(pgid)
	return leaderSample{owns: owns, activity: activity, tids: tids, have: have}
}

// threadGroupRunCount sums every tid in the thread group. A non-leader
// thread's setpgid does not change the leader thread's own counters.
// A tid that appears or disappears between samples is a different tid set.
func threadGroupRunCount(tgid int) (uint64, string, bool) {
	entries, err := os.ReadDir("/proc/" + strconv.Itoa(tgid) + "/task")
	if err != nil {
		return 0, "", false
	}
	var tids []int
	for _, entry := range entries {
		tid, err := strconv.Atoi(entry.Name())
		if err != nil || tid <= 0 {
			continue
		}
		tids = append(tids, tid)
	}
	if len(tids) == 0 {
		return 0, "", false
	}
	sort.Ints(tids)
	var sum uint64
	var names strings.Builder
	for _, tid := range tids {
		n, ok := threadRunCount(tgid, tid)
		if !ok {
			return 0, "", false
		}
		sum += n
		names.WriteString(strconv.Itoa(tid))
		names.WriteByte(',')
	}
	return sum, names.String(), true
}

func threadRunCount(tgid, tid int) (uint64, bool) {
	base := "/proc/" + strconv.Itoa(tgid) + "/task/" + strconv.Itoa(tid)
	raw, err := os.ReadFile(base + "/status")
	if err != nil {
		return 0, false
	}
	var vol, nonvol uint64
	var sawVol, sawNon bool
	for _, line := range strings.Split(string(raw), "\n") {
		fields := strings.Fields(line)
		if len(fields) < 2 {
			continue
		}
		n, err := strconv.ParseUint(fields[len(fields)-1], 10, 64)
		if err != nil {
			continue
		}
		switch fields[0] {
		case "voluntary_ctxt_switches:":
			vol, sawVol = n, true
		case "nonvoluntary_ctxt_switches:":
			nonvol, sawNon = n, true
		}
	}
	if !sawVol || !sawNon {
		return 0, false
	}
	// Context switches stay still when a thread on CPU calls setpgid.
	// schedstat is required evidence for every tid. A missing file does
	// not get replaced by the switch sum.
	sched, err := readSchedstat(base + "/schedstat")
	if err != nil {
		return 0, false
	}
	fields := strings.Fields(string(sched))
	if len(fields) < 3 {
		return 0, false
	}
	execTime, err := strconv.ParseUint(fields[0], 10, 64)
	if err != nil {
		return 0, false
	}
	slices, err := strconv.ParseUint(fields[2], 10, 64)
	if err != nil {
		return 0, false
	}
	return vol + nonvol + execTime + slices, true
}

// testSchedstatUnreadable makes every tid's schedstat read fail. Production
// also fails closed when the file itself cannot be read.
var testSchedstatUnreadable bool

func readSchedstat(path string) ([]byte, error) {
	if testSchedstatUnreadable {
		return nil, os.ErrNotExist
	}
	return os.ReadFile(path)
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
