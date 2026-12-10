//go:build linux

package oscommands

import (
	"bytes"
	"os"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"sync"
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

// testBetweenLeaderObservations runs after one publication is stored and before
// the next starts, once a descendant is proven. It may move processes. It must
// not assign classification state and must not wait for the scan goroutine.
var testBetweenLeaderObservations func()

// testBeforePublishOutside runs after an observation has seen the leader
// outside the group and before that fact is published. It may move processes.
// It must not wait for the scan goroutine.
var testBeforePublishOutside func()

// testAfterWaitPublished runs on the scan after one publication is stored and
// before the next publication is applied to a pid learned after that boundary.
// It may move processes. It must not assign classification state.
var testAfterWaitPublished func()

// testBeforeOverlapRead runs after an inside publication is stored and before
// the next observation reads the leader, while acceptance is still open.
// It may move processes. It must not assign classification state and must not
// wait for the scan goroutine.
var testBeforeOverlapRead func()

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
	// /proc pid entries are walked in ascending order. A publication boundary
	// after the first proven member does not cover pids first learned later.
	sort.Ints(pids)
	watch := newLaunchWatch(pgid)
	defer func() {
		// Before the snapshot is committed, every in-flight observation publishes.
		outside, gap := watch.stop()
		if outside || gap {
			markGroupScanStopped()
		}
	}()
	var out []int
	leaderLost := false
	for _, pid := range pids {
		if pid == pgid && !leaderLost && testAfterLaunchLeaderEntry != nil {
			hook := testAfterLaunchLeaderEntry
			testAfterLaunchLeaderEntry = nil
			hook()
			if testAfterLeaderAbsence != nil {
				rejoin := testAfterLeaderAbsence
				testAfterLeaderAbsence = nil
				rejoin()
			}
			watch.closeInterval()
			noteLeaderLost(&leaderLost)
			continue
		}
		if !leaderLost && watch.proven() && testAfterVerifiedMember != nil {
			hook := testAfterVerifiedMember
			testAfterVerifiedMember = nil
			hook()
			watch.closeInterval()
			noteLeaderLost(&leaderLost)
			continue
		}
		if leaderLost {
			noteLeaderLost(&leaderLost)
			continue
		}
		id, ok := lookupProcIdentity(pid)
		if !ok || id.pid != pid || id.pgid != pgid {
			continue
		}
		token, captured := captureProcIdentity(pid)
		if !captured || token.pid != pid || token.pgid != pgid {
			closeProcIdentity(token)
			continue
		}
		// Acceptance and the next publication are one critical section.
		// A later inside publication does not prove a pid first learned in
		// the interval, and an outside observation removes the token.
		if !watch.tryAccept(pid, pgid, token) {
			// A rejected first candidate must not stop the walk. The descendant
			// whose own observations still see the leader inside is still proven.
			if pid != pgid && (watch.proven() || watch.intervalClosed()) {
				noteLeaderLost(&leaderLost)
			}
			continue
		}
		out = append(out, pid)
	}
	return out
}

// launchWatch publishes each leader observation. Two publications that both
// see the leader inside do not cover the interval between them.
type launchWatch struct {
	mu               sync.Mutex
	cv               *sync.Cond
	publishing       bool
	inflight         int
	publishedSeq     uint64
	outsideSeq       uint64
	accepting        int
	chained          bool
	allowOverlapHook bool
	outside          bool
	gap              bool
	provenN          int
	intervalHookRan  bool
	stopReq          bool
	exited           chan struct{}
}

func newLaunchWatch(pgid int) *launchWatch {
	w := &launchWatch{exited: make(chan struct{})}
	w.cv = sync.NewCond(&w.mu)
	go w.run(pgid)
	return w
}

func (w *launchWatch) run(pgid int) {
	defer close(w.exited)
	for {
		w.mu.Lock()
		if w.stopReq {
			w.publishing = false
			w.inflight = 0
			w.cv.Broadcast()
			w.mu.Unlock()
			return
		}
		// The interval after a proven member is not covered by the next
		// inside publication. Run the hook here, before that publication,
		// and only when the scan is not inside acceptance.
		if w.provenN > 0 && !w.intervalHookRan && w.accepting == 0 && w.inflight == 0 {
			w.gap = true
			w.intervalHookRan = true
			between := testBetweenLeaderObservations
			testBetweenLeaderObservations = nil
			w.mu.Unlock()
			if between != nil {
				between()
			}
			w.mu.Lock()
			if w.stopReq {
				w.publishing = false
				w.inflight = 0
				w.cv.Broadcast()
				w.mu.Unlock()
				return
			}
		}
		if w.inflight == 0 {
			w.publishing = true
			w.inflight++
			w.cv.Broadcast()
		}
		w.mu.Unlock()

		saw := !launchLeaderOwns(pgid)
		// The leader read is done and w.outside is still unset. Acceptance
		// waits until the store below, so a publishedSeq bump cannot hide it.
		if saw && testBeforePublishOutside != nil {
			hook := testBeforePublishOutside
			testBeforePublishOutside = nil
			hook()
		}

		w.mu.Lock()
		if saw {
			w.outside = true
		}
		if w.inflight > 0 {
			w.inflight--
		}
		w.publishing = false
		w.publishedSeq++
		if saw {
			w.outsideSeq = w.publishedSeq
		}
		// An inside publication is not enough to keep a candidate. The next
		// read still overlaps this acceptance and stays in flight before any
		// waiter observes a settled inside result.
		chain := w.accepting > 0 && !w.chained && !saw && !w.stopReq
		if chain {
			w.chained = true
			w.inflight++
			w.publishing = true
			allow := w.allowOverlapHook
			w.allowOverlapHook = false
			w.cv.Broadcast()
			w.mu.Unlock()
			if allow && testBeforeOverlapRead != nil {
				hook := testBeforeOverlapRead
				testBeforeOverlapRead = nil
				hook()
			}
			continue
		}
		w.cv.Broadcast()
		w.mu.Unlock()
		runtime.Gosched()
	}
}

func (w *launchWatch) proven() bool {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.provenN > 0
}

func (w *launchWatch) closeInterval() {
	w.mu.Lock()
	w.gap = true
	w.mu.Unlock()
}

func (w *launchWatch) intervalClosed() bool {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.gap
}

// tryAccept commits token only after every observation that overlaps
// acceptance has stored its result. A publishedSeq bump from an inside
// observation is not that decision: a later read may already have seen the
// leader outside and not stored w.outside yet. The caller must not close
// token; this function keeps it or closes it.
func (w *launchWatch) tryAccept(pid, pgid int, token procToken) bool {
	w.mu.Lock()
	for (w.publishing || w.inflight > 0) && !w.stopReq {
		w.cv.Wait()
	}
	postProof := pid != pgid && w.provenN > 0
	if w.stopReq || (!postProof && w.gap) {
		w.mu.Unlock()
		closeProcIdentity(token)
		return false
	}
	startSeq := w.publishedSeq
	w.accepting++
	w.chained = false
	w.allowOverlapHook = pid != pgid && w.provenN == 0 && testBeforeOverlapRead != nil
	w.mu.Unlock()

	if postProof && testAfterWaitPublished != nil {
		hook := testAfterWaitPublished
		testAfterWaitPublished = nil
		hook()
	}
	addVerifiedMember(token)

	w.mu.Lock()
	for !w.stopReq && (w.inflight > 0 || w.publishing || w.publishedSeq == startSeq) {
		w.cv.Wait()
	}
	// Sample only after the overlapping read has stored its result.
	overlappedOutside := w.outsideSeq > startSeq
	w.accepting--
	w.cv.Broadcast()
	drop := postProof || overlappedOutside || w.stopReq
	if drop {
		if postProof || w.provenN > 0 {
			w.gap = true
		}
	} else if pid != pgid {
		w.provenN++
		// Later pids are on the far side of this publication.
		w.gap = true
	}
	w.mu.Unlock()
	if drop {
		removeVerifiedMember(token)
		return false
	}
	return true
}

func (w *launchWatch) stop() (outside, gap bool) {
	w.mu.Lock()
	w.stopReq = true
	w.cv.Broadcast()
	w.mu.Unlock()
	<-w.exited

	w.mu.Lock()
	if w.provenN > 0 {
		w.gap = true
	}
	between := testBetweenLeaderObservations
	testBetweenLeaderObservations = nil
	testBeforePublishOutside = nil
	testAfterWaitPublished = nil
	testBeforeOverlapRead = nil
	outside, gap = w.outside, w.gap
	w.mu.Unlock()
	if between != nil && gap {
		between()
	}
	return outside, gap
}

func markGroupScanStopped() { groupScanStopped = true }

func clearGroupScanStopped() { groupScanStopped = false }

func addVerifiedMember(id procToken) {
	verifiedDuringScan = append(verifiedDuringScan, id)
}

// removeVerifiedMember drops a token added during this scan and closes it.
// The caller holds descendantMu. A gap token removed here is not signaled.
func removeVerifiedMember(id procToken) {
	kept := verifiedDuringScan[:0]
	for _, cur := range verifiedDuringScan {
		if cur.pid == id.pid {
			closeProcIdentity(cur)
			continue
		}
		kept = append(kept, cur)
	}
	verifiedDuringScan = kept
}

func clearVerifiedMembers() {
	for _, id := range verifiedDuringScan {
		closeProcIdentity(id)
	}
	verifiedDuringScan = nil
}

// noteLeaderLost sticks for later pids in this scan and for the next one.
// clearGroupScanStopped must not reopen the group; leftLaunchGroup does that.
func noteLeaderLost(leaderLost *bool) {
	*leaderLost = true
	markGroupScanStopped()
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
