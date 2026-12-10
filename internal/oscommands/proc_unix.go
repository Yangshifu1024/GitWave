//go:build unix

package oscommands

import (
	"errors"
	"os"
	"os/exec"
	"sync"
	"syscall"
	"time"
)

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
}

type childState int

const (
	childRunning childState = iota
	childZombie
	childReaped
	childUnknown
)

func childAlreadyExited(pid int) bool {
	switch directChildState(pid) {
	case childZombie, childReaped:
		return true
	default:
		return false
	}
}

func afterProcessStart(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return nil
	}
	// Capture while this process is the one Start created. A later lookup of
	// the same number can name a different process.
	id, ok := captureProcIdentity(cmd.Process.Pid)
	if !ok {
		id = procToken{pid: cmd.Process.Pid, handle: -1}
	}
	// Setpgid assigns this pid as the process group at launch. A later
	// proc_info read can already show a group the child moved into.
	id.pid = cmd.Process.Pid
	id.pgid = cmd.Process.Pid
	descendantMu.Lock()
	directChild[cmd.Process] = id
	descendantMu.Unlock()
	return nil
}

func armSuspendedStart(*exec.Cmd) {}

func releaseStartedProcess(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	descendantMu.Lock()
	ids := descendantIDs[cmd.Process]
	delete(descendantIDs, cmd.Process)
	direct := directChild[cmd.Process]
	delete(directChild, cmd.Process)
	delete(reapReady, cmd.Process)
	delete(killClaim, cmd.Process)
	delete(leftLaunchGroup, cmd.Process)
	descendantMu.Unlock()
	for _, id := range ids {
		closeProcIdentity(id)
	}
	closeProcIdentity(direct)
}

func closeProcIdentity(id procToken) {
	// handle 0 is stdin. A captured pidfd is a new descriptor.
	if id.handle > 0 {
		_ = syscall.Close(id.handle)
	}
}

// procToken is a descendant's identity, captured while the direct child's
// process-group id still belongs to that child. pid is the number observed
// at capture. Delivery signals handle or version, not a pid re-checked later.
// handle is a pidfd, or -1 when the platform has no fd for the process.
type procToken struct {
	pid     int
	pgid    int
	start   uint64
	start2  uint64
	version uint32
	handle  int
}

var descendantMu sync.Mutex
var descendantIDs = map[*os.Process][]procToken{}

// directChild is the identity captured at start, before Wait can reap it.
var directChild = map[*os.Process]procToken{}

// reapReady is set once the waiter is allowed to reap. Group listing after
// that can observe a recycled process-group id.
var reapReady = map[*os.Process]bool{}

// killClaim records that the signal of the captured direct-child identity
// was accepted. Process.Kill and the signal call returning nil are not this claim.
var killClaim = map[*os.Process]bool{}

// leftLaunchGroup is set when the direct child moves out of the process group
// assigned at launch. The old id can then belong to someone else.
var leftLaunchGroup = map[*os.Process]bool{}

// testDirectChildState, when set, overrides the liveness probe.
var testDirectChildState func(pid int) (childState, bool)

// Referenced so a test can observe that cancellation does not signal a group.
var _ = testOnGroupSignal

func noteExitedChild(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return
	}
	pid := cmd.Process.Pid
	for {
		switch observeChildState(pid) {
		case childZombie:
			// Snapshot only if this corpse is still a member of the launch
			// group. A zombie is not assumed to own it. Wait is what makes
			// the id reusable, so the snapshot has to finish first.
			descendantMu.Lock()
			snapshotIfOriginalGroupLocked(cmd)
			reapReady[cmd.Process] = true
			descendantMu.Unlock()
			return
		case childReaped, childUnknown:
			// Reaped, or the probe cannot tell. Do not list a group that may
			// already belong to someone else. Let Wait reap the child.
			descendantMu.Lock()
			reapReady[cmd.Process] = true
			descendantMu.Unlock()
			return
		}
		time.Sleep(5 * time.Millisecond)
	}
}

func observeChildState(pid int) childState {
	if testDirectChildState != nil {
		if state, ok := testDirectChildState(pid); ok {
			return state
		}
	}
	return directChildState(pid)
}

// groupGenerations reads each member once. The pgid and the signal identity
// come from that observation. A pid reused after the number was listed is not
// kept, because its record does not belong to pgid.
func groupGenerations(pgid int) []procToken {
	if pgid <= 0 {
		return nil
	}
	pids := groupMemberPIDs(pgid)
	verified := takeVerifiedMembers()
	_ = takeGroupScanStopped()
	if len(verified) > 0 {
		var ids []procToken
		for _, id := range verified {
			if id.pid <= 0 || id.pid == pgid || id.pgid != pgid {
				closeProcIdentity(id)
				continue
			}
			ids = append(ids, id)
		}
		return ids
	}
	var ids []procToken
	for _, pid := range pids {
		if pid <= 0 || pid == pgid {
			continue
		}
		id, ok := captureProcIdentity(pid)
		if !ok || id.pid != pid || id.pgid != pgid {
			closeProcIdentity(id)
			continue
		}
		ids = append(ids, id)
	}
	return ids
}

// groupScanStopped reports that a /proc scan read a pid after the launch
// leader had left the group. Those new pids are not members. Identities
// already verified while ownership held stay stored.
var groupScanStopped bool

func markGroupScanStopped() { groupScanStopped = true }

func clearGroupScanStopped() { groupScanStopped = false }

func takeGroupScanStopped() bool {
	stopped := groupScanStopped
	groupScanStopped = false
	return stopped
}

// verifiedDuringScan holds identities captured while the leader still owned
// the launch group. Snapshot must use these tokens and must not open the pid again.
var verifiedDuringScan []procToken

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

func takeVerifiedMembers() []procToken {
	ids := verifiedDuringScan
	verifiedDuringScan = nil
	return ids
}

// testAfterLaunchOwnership, when set, runs after the launch-group listing has
// shown the leader and before those pids are captured. Production leaves it nil.
// A process started here is not in the listing already taken.
var testAfterLaunchOwnership func()

func snapshotDescendants(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	descendantMu.Lock()
	snapshotIfOriginalGroupLocked(cmd)
	descendantMu.Unlock()
}

// snapshotIfOriginalGroupLocked lists the process group only while the
// captured direct child still owns it. The caller holds descendantMu.
func snapshotIfOriginalGroupLocked(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	if reapReady[cmd.Process] {
		return
	}
	stored, ok := directChild[cmd.Process]
	if !ok || stored.pid <= 0 {
		return
	}
	if leftLaunchGroup[cmd.Process] || stored.pgid <= 0 {
		return
	}
	// One listing both proves the leader is in the launch group and supplies
	// the only candidates. A pid read after the leader has left is not a member.
	members := groupMemberPIDs(stored.pgid)
	stopped := takeGroupScanStopped()
	verified := takeVerifiedMembers()
	owns := false
	for _, pid := range members {
		if pid == stored.pid {
			owns = true
			break
		}
	}
	// The leader row can be missing because the scan stopped first. Identities
	// already verified while ownership held are still retained.
	if !owns && len(verified) == 0 {
		if directChildState(stored.pid) != childZombie {
			leftLaunchGroup[cmd.Process] = true
		}
		return
	}
	if owns && testAfterLaunchOwnership != nil {
		hook := testAfterLaunchOwnership
		testAfterLaunchOwnership = nil
		descendantMu.Unlock()
		hook()
		descendantMu.Lock()
	}
	if stopped {
		// Departure sticks for this process. Do not recapture raw pids, and
		// do not replace identities verified while ownership held.
		if len(verified) > 0 {
			retainVerified(cmd, stored, verified, true)
		}
		if directChildState(stored.pid) != childZombie && (owns || len(verified) > 0) {
			leftLaunchGroup[cmd.Process] = true
		}
		return
	}
	if len(verified) > 0 {
		// These tokens were captured while the leader still owned the group.
		// Do not open the raw pid again.
		retainVerified(cmd, stored, verified, false)
		return
	}
	// These pids are the only candidates. Listing the group again would
	// accept a process that entered after the leader left. If the leader
	// has left by the time a candidate is captured, drop it when this
	// capture does not still name the launch group. A descendant that
	// stayed is kept; cleanup terminates that token and does not signal
	// the direct child.
	var ids []procToken
	for _, pid := range members {
		if pid <= 0 || pid == stored.pid {
			continue
		}
		id, ok := captureProcIdentity(pid)
		if !ok || id.pid != pid || id.pgid != stored.pgid {
			closeProcIdentity(id)
			continue
		}
		ids = append(ids, id)
	}
	if len(ids) == 0 {
		return
	}
	prev := descendantIDs[cmd.Process]
	descendantIDs[cmd.Process] = ids
	for _, id := range prev {
		closeProcIdentity(id)
	}
}

// retainVerified stores identities captured while ownership held.
// merge keeps tokens already stored from an earlier verification.
func retainVerified(cmd *exec.Cmd, stored procToken, verified []procToken, merge bool) {
	seen := make(map[int]bool)
	var ids []procToken
	if merge {
		ids = append(ids, descendantIDs[cmd.Process]...)
		for _, id := range ids {
			seen[id.pid] = true
		}
	}
	for _, id := range verified {
		if id.pid <= 0 || id.pid == stored.pid || seen[id.pid] {
			closeProcIdentity(id)
			continue
		}
		ids = append(ids, id)
		seen[id.pid] = true
	}
	if !merge && len(ids) == 0 {
		return
	}
	if !merge {
		prev := descendantIDs[cmd.Process]
		descendantIDs[cmd.Process] = ids
		for _, id := range prev {
			closeProcIdentity(id)
		}
		return
	}
	descendantIDs[cmd.Process] = ids
}

func cleanupDescendants(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	descendantMu.Lock()
	ids := descendantIDs[cmd.Process]
	delete(descendantIDs, cmd.Process)
	leader := cmd.Process.Pid
	if stored, ok := directChild[cmd.Process]; ok && stored.pid > 0 {
		leader = stored.pid
	}
	descendantMu.Unlock()
	for _, id := range ids {
		if id.pid <= 0 || id.pid == leader {
			closeProcIdentity(id)
			continue
		}
		// Signal the identity captured with the original group, not a pid
		// looked up again after that group id can be reused.
		_ = deliverSignal(id)
		closeProcIdentity(id)
	}
}

func processStillRunning(cmd *exec.Cmd) bool {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return false
	}
	// kill(pid, 0) succeeds for a zombie. An exited child that Wait has not
	// reaped is not still running.
	if childAlreadyExited(cmd.Process.Pid) {
		return false
	}
	err := syscall.Kill(cmd.Process.Pid, 0)
	return err == nil
}

func endedByCancellationKill(waitErr error) bool {
	var exitErr *exec.ExitError
	if !errors.As(waitErr, &exitErr) || exitErr == nil {
		return false
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	return ok && status.Signaled() && status.Signal() == syscall.SIGKILL
}

func killProcessTree(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil || cmd.Process.Pid <= 0 {
		return errNoProcess
	}
	// List the group only before the waiter reaps the child. Cleanup signals
	// identities already captured, and does not decide the direct child's status.
	descendantMu.Lock()
	snapshotIfOriginalGroupLocked(cmd)
	descendantMu.Unlock()
	direct := killDirectChild(cmd)
	cleanupDescendants(cmd)
	return direct
}

// cancellationKillClaimed is true only after the identity captured at start
// accepted the signal. killErr nil is not that event.
func cancellationKillClaimed(cmd *exec.Cmd, _ error) bool {
	if cmd == nil || cmd.Process == nil {
		return false
	}
	return claimDirectKill(cmd.Process)
}

// claimDirectKill reports whether the captured direct-child identity was
// signaled while that process was still alive. A nil error from the kill is
// not this report.
func claimDirectKill(proc *os.Process) bool {
	if proc == nil {
		return false
	}
	descendantMu.Lock()
	defer descendantMu.Unlock()
	ok := killClaim[proc]
	delete(killClaim, proc)
	return ok
}

// killDirectChild classifies from the delivery, not from Process.Kill.
// Process.Kill returns nil for a zombie, so that nil is not proof this call
// ended a live child. An unknown probe still terminates the original process.
func killDirectChild(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil {
		return errNoProcess
	}
	if testBeforeDirectSignal != nil {
		testBeforeDirectSignal(cmd)
	}
	state := observeChildState(cmd.Process.Pid)
	if state == childRunning && testAfterFinalProbe != nil {
		// The hook may signal the child. It does not choose the result.
		testAfterFinalProbe(cmd)
	}
	switch state {
	case childReaped:
		return errProcessExited
	case childUnknown:
		if err := cmd.Process.Kill(); err != nil {
			return err
		}
		// The probe could not see whether the child was alive. Nil is ambiguous.
		return errProcessExited
	default:
		// Signal only the identity captured at start. A nil from that call, or
		// from Process.Kill on a zombie, does not by itself record a claim.
		if err := signalLiveChild(cmd); err != nil {
			if cmd.Process != nil && childStillUnreaped(cmd.Process.Pid) {
				_ = cmd.Process.Kill()
			}
			return errProcessExited
		}
		return nil
	}
}

// childStillUnreaped reports that pid is still this process's child. A reused
// number is not our child and must not be signaled.
func childStillUnreaped(pid int) bool {
	switch directChildState(pid) {
	case childRunning, childZombie:
		return true
	default:
		return false
	}
}

func signalLiveChild(cmd *exec.Cmd) error {
	if cmd == nil || cmd.Process == nil {
		return errProcessExited
	}
	descendantMu.Lock()
	id, ok := directChild[cmd.Process]
	descendantMu.Unlock()
	if !ok || cmd.Process.Pid != id.pid {
		return errProcessExited
	}
	// End the process when it is still the one captured at start. Process.Kill
	// and the captured signal both return nil for a zombie, so neither nil is
	// a claim. An independent SIGKILL keeps the status the OS recorded.
	if sameCapturedStart(id) {
		_ = cmd.Process.Kill()
		return errProcessExited
	}
	_ = signalCapturedChild(id)
	return errProcessExited
}

// sameCapturedStart reports that pid is still the process captured in id.
// It does not return a token for the caller to signal.
func sameCapturedStart(id procToken) bool {
	if directChildState(id.pid) != childRunning {
		return false
	}
	cur, ok := lookupProcIdentity(id.pid)
	if !ok {
		return false
	}
	defer closeProcIdentity(cur)
	return cur.pid == id.pid && cur.start == id.start && cur.start2 == id.start2
}
