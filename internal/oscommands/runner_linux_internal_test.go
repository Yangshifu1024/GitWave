//go:build linux

package oscommands

import (
	"bufio"
	"io"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"
	"unsafe"
)

func TestStartWaitLinuxPidfdMatchesGroupRecord(t *testing.T) {
	original := exec.Command("sleep", "30")
	if err := original.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = original.Process.Kill()
		_, _ = original.Process.Wait()
	})
	replacement := exec.Command("sleep", "30")
	if err := replacement.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = replacement.Process.Kill()
		_, _ = replacement.Process.Wait()
	})
	before, ok := lookupProcIdentity(original.Process.Pid)
	if !ok {
		t.Fatal("original group record was not readable")
	}
	// A descriptor opened for the replacement must not be stored with the
	// original process's group record.
	replFD, err := pidfdOpen(replacement.Process.Pid)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Close(replFD) })
	got, ok := captureProcIdentity(original.Process.Pid)
	if !ok || got.handle <= 0 || pidfdExited(got.handle) {
		t.Fatal("original pidfd was not captured live")
	}
	t.Cleanup(func() { closeProcIdentity(got) })
	if got.handle == replFD || got.pid != before.pid {
		t.Fatalf("captured %+v with replacement fd %d, previous %+v", got, replFD, before)
	}
	if err := deliverSignal(got); err != nil {
		t.Fatal(err)
	}
	if err := syscall.Kill(replacement.Process.Pid, 0); err != nil {
		t.Fatalf("replacement pidfd was signaled: %v", err)
	}
}

func TestStartWaitLinuxExitedPidfdIsNotKept(t *testing.T) {
	cmd := exec.Command("sleep", "30")
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	fd, err := pidfdOpen(cmd.Process.Pid)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Close(fd) })
	if err := cmd.Process.Kill(); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for !pidfdExited(fd) && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if !pidfdExited(fd) {
		t.Fatal("pidfd did not report the target exited")
	}
	got, ok := captureProcIdentity(cmd.Process.Pid)
	if ok {
		closeProcIdentity(got)
		t.Fatal("pidfd whose target exited during capture was kept")
	}
}

func TestStartWaitLinuxLiveGrandchildIsCaptured(t *testing.T) {
	cmd := exec.Command("sh", "-c", "sleep 60 & echo $!; wait")
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
			_, _ = cmd.Process.Wait()
		}
	})
	line, err := bufio.NewReader(stdout).ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	sleepPid, err := strconv.Atoi(strings.TrimSpace(line))
	if err != nil || sleepPid <= 0 {
		t.Fatalf("descendant pid %q: %v", line, err)
	}
	t.Cleanup(func() { _ = syscall.Kill(sleepPid, syscall.SIGKILL) })
	fd, err := pidfdOpen(sleepPid)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Close(fd) })
	errno := waitidPidfdErrno(fd)
	if errno != syscall.ECHILD {
		t.Fatalf("waitid on live grandchild = %v, want ECHILD", errno)
	}
	if pidfdExited(fd) {
		t.Fatal("ECHILD rejected a live grandchild pidfd")
	}
	got, ok := captureProcIdentity(sleepPid)
	if !ok || got.pid != sleepPid || got.handle <= 0 || pidfdExited(got.handle) {
		closeProcIdentity(got)
		t.Fatal("live grandchild was not captured")
	}
	closeProcIdentity(got)
	if err := syscall.Kill(sleepPid, syscall.SIGKILL); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for !pidfdExited(fd) && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if !pidfdExited(fd) {
		t.Fatal("exited grandchild pidfd was still treated as live")
	}
	got, ok = captureProcIdentity(sleepPid)
	if ok {
		closeProcIdentity(got)
		t.Fatal("pidfd whose grandchild had exited was kept")
	}
}

func waitidPidfdErrno(fd int) syscall.Errno {
	var info [128]byte
	_, _, errno := syscall.Syscall6(
		syscall.SYS_WAITID,
		3, // P_PIDFD
		uintptr(fd),
		uintptr(unsafe.Pointer(&info[0])),
		1|4|0x1000000, // WNOHANG|WEXITED|WNOWAIT
		0,
		0,
	)
	return errno
}

func TestStartWaitLinuxLeaderLeavesDuringProcScan(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join := dir + "/join"
	leave := dir + "/leave"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	// Started first so its /proc entry is read before the leader. It joins the
	// launch group while the leader still owns that group, and holds the pipe.
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, helper = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
time.sleep(60)
`, leave, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	dgid, err := syscall.Getpgid(descendant.Process.Pid)
	if err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want launch group %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
		testAfterLaunchLeaderEntry = nil
	})
	var hookErr string
	testAfterLaunchLeaderEntry = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not leave before the unrelated process was read"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	ugid, err := syscall.Getpgid(unrelated.Process.Pid)
	if err != nil || ugid != leader.Process.Pid {
		t.Fatalf("unrelated pgid = %d, err %v; want it to have entered %d during the scan", ugid, err, leader.Process.Pid)
	}
	descendantMu.Lock()
	var found bool
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("unrelated pid %d read after the leader left was snapshotted", id.pid)
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant verified while the leader owned the group was dropped")
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the launch-group descendant was not terminated")
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestStartWaitLinuxLeaderRejoinDoesNotKeepEntrant(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
while not os.path.exists(rejoin):
    time.sleep(0.02)
os.setpgid(0, os.getpid())
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
		testAfterLaunchLeaderEntry = nil
		testAfterLeaderAbsence = nil
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterLaunchLeaderEntry = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not leave before rejoining"
	}
	testAfterLeaderAbsence = func() {
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not rejoin the launch group"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want rejoin %d", lgid, err, leader.Process.Pid)
	}
	if ugid, err := syscall.Getpgid(unrelated.Process.Pid); err != nil || ugid != leader.Process.Pid {
		t.Fatalf("unrelated pgid = %d, err %v; want %d", ugid, err, leader.Process.Pid)
	}
	descendantMu.Lock()
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("unrelated pid %d that entered while the leader was gone was snapshotted", id.pid)
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant verified while the leader owned the group was dropped")
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the launch-group descendant was not terminated")
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestStartWaitLinuxScanStopsBeforeLeaderRow(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave := dir+"/join", dir+"/leave"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, helper = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
time.sleep(60)
`, leave, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterVerifiedMember = nil
		testAfterLaunchLeaderEntry = nil
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	opened := map[int]int{}
	testOnCapture = func(pid int) { opened[pid]++ }
	leaderRow := false
	testAfterLaunchLeaderEntry = func() { leaderRow = true }
	var hookErr string
	testAfterVerifiedMember = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid != leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not leave before its row"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if leaderRow {
		t.Fatal("scan reached the leader row after ownership was lost")
	}
	if opened[descendant.Process.Pid] != 1 {
		t.Fatalf("descendant pid opened %d times, want 1", opened[descendant.Process.Pid])
	}
	if opened[leader.Process.Pid] != 0 {
		t.Fatalf("leader pid opened %d times after the scan stopped", opened[leader.Process.Pid])
	}
	descendantMu.Lock()
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("member verified before the leader row was discarded")
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the launch-group descendant was not terminated")
	}
	if opened[descendant.Process.Pid] != 1 {
		t.Fatalf("cleanup opened the descendant pid again (%d)", opened[descendant.Process.Pid])
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
}

func TestStartWaitLinuxRejoinBetweenSamplesDropsEntrant(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
while not os.path.exists(rejoin):
    time.sleep(0.02)
os.setpgid(0, os.getpid())
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterVerifiedMember = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterVerifiedMember = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				break
			}
			time.Sleep(10 * time.Millisecond)
		}
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
		if lerr != nil || uerr != nil || lgid == leader.Process.Pid || ugid != leader.Process.Pid {
			hookErr = "leader did not leave before the unrelated process joined"
			return
		}
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait = time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr = syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not rejoin before the next ownership sample"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want rejoin %d", lgid, err, leader.Process.Pid)
	}
	if ugid, err := syscall.Getpgid(unrelated.Process.Pid); err != nil || ugid != leader.Process.Pid {
		t.Fatalf("unrelated pgid = %d, err %v; want %d", ugid, err, leader.Process.Pid)
	}
	descendantMu.Lock()
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("unrelated pid %d matched between ownership samples was snapshotted", id.pid)
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant verified before the gap was dropped")
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the launch-group descendant was not terminated")
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestStartWaitLinuxDepartureSticksOnNextScan(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
while not os.path.exists(rejoin):
    time.sleep(0.02)
os.setpgid(0, os.getpid())
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterLaunchLeaderEntry = nil
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterLaunchLeaderEntry = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not leave on the first scan"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	descendantMu.Lock()
	if _, stuck := leftLaunchGroup[leader.Process]; !stuck {
		descendantMu.Unlock()
		t.Fatal("observed departure was forgotten after the leader row was accepted")
	}
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("first scan kept the unrelated entrant")
		}
		if id.pid == descendant.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("first scan dropped the identity verified while the leader owned the group")
	}
	if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline = time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if lerr == nil && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want rejoin %d", lgid, err, leader.Process.Pid)
	}
	opened := 0
	testOnCapture = func(pid int) {
		if pid == descendant.Process.Pid || pid == unrelated.Process.Pid {
			opened++
		}
	}
	snapshotDescendants(leader)
	if opened != 0 {
		t.Fatalf("second scan opened a raw pid %d times", opened)
	}
	descendantMu.Lock()
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("second scan admitted the unrelated process after the leader rejoined")
		}
	}
	descendantMu.Unlock()
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the identity from the first scan was not terminated")
	}
	if opened != 0 {
		t.Fatalf("cleanup opened a raw pid (%d)", opened)
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestStartWaitLinuxPostCaptureLossDropsToken(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave := dir+"/join", dir+"/leave"
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, helper = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
time.sleep(60)
`, leave, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	opened := 0
	var hookErr string
	testOnCapture = func(pid int) {
		if pid != descendant.Process.Pid {
			return
		}
		opened++
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid != leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader was still in the launch group after capture"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if opened != 1 {
		t.Fatalf("descendant pid opened %d times during capture, want 1", opened)
	}
	descendantMu.Lock()
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == descendant.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("token captured across the leader leaving was stored")
		}
	}
	descendantMu.Unlock()
	cleanupDescendants(leader)
	if opened != 1 {
		t.Fatalf("cleanup opened the raw pid again (%d)", opened)
	}
}

func TestStartWaitLinuxNonLeaderThreadMovesGroup(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	// The main thread blocks in one sleep. A different thread calls setpgid,
	// so the leader thread's own counters do not have to change.
	leader := exec.Command("python3", "-c", `
import os, sys, time, threading
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
def mover():
    while not os.path.exists(leave):
        time.sleep(0.02)
    os.setpgid(0, helper)
    while not os.path.exists(rejoin):
        time.sleep(0.02)
    os.setpgid(0, os.getpid())
    while True:
        time.sleep(60)
threading.Thread(target=mover, daemon=True).start()
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterVerifiedMember = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		tasks, _ := os.ReadDir("/proc/" + strconv.Itoa(leader.Process.Pid) + "/task")
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid && len(tasks) >= 2 {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	if tasks, err := os.ReadDir("/proc/" + strconv.Itoa(leader.Process.Pid) + "/task"); err != nil || len(tasks) < 2 {
		t.Fatalf("leader threads = %d, err %v; want a non-leader thread", len(tasks), err)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterVerifiedMember = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				break
			}
			time.Sleep(10 * time.Millisecond)
		}
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
		if lerr != nil || uerr != nil || lgid == leader.Process.Pid || ugid != leader.Process.Pid {
			hookErr = "non-leader thread did not move the process out"
			return
		}
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait = time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr = syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "non-leader thread did not move the process back"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want the thread to have moved it back", lgid, err)
	}
	if ugid, err := syscall.Getpgid(unrelated.Process.Pid); err != nil || ugid != leader.Process.Pid {
		t.Fatalf("unrelated pgid = %d, err %v; want %d", ugid, err, leader.Process.Pid)
	}
	descendantMu.Lock()
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatalf("unrelated pid %d joined while a non-leader thread had the group was snapshotted", id.pid)
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant verified before the thread moved the group was dropped")
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the launch-group descendant was not terminated")
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestStartWaitLinuxRunCountStopSticksOnNextScan(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
while not os.path.exists(rejoin):
    time.sleep(0.02)
os.setpgid(0, os.getpid())
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterVerifiedMember = nil
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterVerifiedMember = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				break
			}
			time.Sleep(10 * time.Millisecond)
		}
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait = time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader was still outside the group when the hook returned"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want it back before the sample", lgid, err)
	}
	descendantMu.Lock()
	if _, stuck := leftLaunchGroup[leader.Process]; !stuck {
		descendantMu.Unlock()
		t.Fatal("run-count change did not stick after the leader was back in the group")
	}
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("scan stored a pid matched after the run count changed")
		}
		if id.pid == descendant.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("identity verified before the run count changed was dropped")
	}
	opened := 0
	testOnCapture = func(pid int) {
		if pid == descendant.Process.Pid || pid == unrelated.Process.Pid {
			opened++
		}
	}
	snapshotDescendants(leader)
	if opened != 0 {
		t.Fatalf("second scan opened a raw pid %d times", opened)
	}
	descendantMu.Lock()
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("second scan admitted the entrant after a count-only stop")
		}
	}
	descendantMu.Unlock()
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the identity from before the count change was not terminated")
	}
	if opened != 0 {
		t.Fatalf("cleanup opened the raw pid again (%d)", opened)
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

func TestStartWaitLinuxMissingSchedstatDropsEntrant(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, sys, time, threading
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
def mover():
    while not os.path.exists(leave):
        time.sleep(0.02)
    os.setpgid(0, helper)
    while not os.path.exists(rejoin):
        time.sleep(0.02)
    os.setpgid(0, os.getpid())
    while True:
        time.sleep(60)
threading.Thread(target=mover, daemon=True).start()
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterVerifiedMember = nil
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		tasks, _ := os.ReadDir("/proc/" + strconv.Itoa(leader.Process.Pid) + "/task")
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid && len(tasks) >= 2 {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterVerifiedMember = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				break
			}
			time.Sleep(10 * time.Millisecond)
		}
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait = time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader was still outside the group when schedstat was hidden"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	descendantMu.Lock()
	if _, stuck := leftLaunchGroup[leader.Process]; !stuck {
		descendantMu.Unlock()
		t.Fatal("uncovered group transition did not stick")
	}
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("unrelated pid matched without schedstat was snapshotted")
		}
		if id.pid == descendant.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant verified before schedstat was hidden was dropped")
	}
	opened := 0
	testOnCapture = func(pid int) {
		if pid == descendant.Process.Pid || pid == unrelated.Process.Pid {
			opened++
		}
	}
	snapshotDescendants(leader)
	if opened != 0 {
		t.Fatalf("second scan opened a raw pid %d times", opened)
	}
	descendantMu.Lock()
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("second scan admitted the entrant after schedstat was unreadable")
		}
	}
	descendantMu.Unlock()
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the identity verified before the uncovered sample was not terminated")
	}
	if opened != 0 {
		t.Fatalf("cleanup opened the raw pid again (%d)", opened)
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

// The leave, join, and rejoin run after the census observation has published
// and before a later observation could admit the entrant. Both observations
// can see the leader inside. The pid that joined in that interval is not kept.
func TestStartWaitLinuxIntervalBetweenObservationsDropsEntrant(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
while not os.path.exists(rejoin):
    time.sleep(0.02)
os.setpgid(0, os.getpid())
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testBetweenLeaderObservations = nil
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testBetweenLeaderObservations = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid != leader.Process.Pid && ugid == leader.Process.Pid {
				break
			}
			time.Sleep(10 * time.Millisecond)
		}
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
		if lerr != nil || uerr != nil || lgid == leader.Process.Pid || ugid != leader.Process.Pid {
			hookErr = "leader did not leave before the unrelated process joined"
			return
		}
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait = time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr = syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not rejoin between observations"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want rejoin %d", lgid, err, leader.Process.Pid)
	}
	if ugid, err := syscall.Getpgid(unrelated.Process.Pid); err != nil || ugid != leader.Process.Pid {
		t.Fatalf("unrelated pgid = %d, err %v; want %d", ugid, err, leader.Process.Pid)
	}
	descendantMu.Lock()
	if _, stuck := leftLaunchGroup[leader.Process]; !stuck {
		descendantMu.Unlock()
		t.Fatal("interval between observations did not stop the next scan")
	}
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("unrelated pid that joined between observations was snapshotted")
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant proven before the interval was dropped")
	}
	opened := 0
	testOnCapture = func(pid int) {
		if pid == descendant.Process.Pid || pid == unrelated.Process.Pid {
			opened++
		}
	}
	snapshotDescendants(leader)
	if opened != 0 {
		t.Fatalf("second scan opened a raw pid %d times", opened)
	}
	descendantMu.Lock()
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("second scan admitted the entrant from the interval")
		}
	}
	descendantMu.Unlock()
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the descendant proven before the interval was not terminated")
	}
	if opened != 0 {
		t.Fatalf("cleanup opened the raw pid again (%d)", opened)
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

// The watcher has seen the leader outside and has not published yet. The
// rejoin in that window must not commit the unrelated token.
func TestStartWaitLinuxUnpublishedDepartureDropsEntrant(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin, seen := dir+"/join", dir+"/leave", dir+"/rejoin", dir+"/seen"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
while not os.path.exists(rejoin):
    time.sleep(0.02)
os.setpgid(0, os.getpid())
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterVerifiedMember = nil
		testBeforePublishOutside = nil
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if derr == nil && lerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
leave, leader = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, leave, strconv.Itoa(leader.Process.Pid))
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterVerifiedMember = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid != leader.Process.Pid {
				if err := os.WriteFile(seen, []byte("x"), 0o644); err != nil {
					hookErr = err.Error()
				}
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not leave before the departure was published"
	}
	testBeforePublishOutside = func() {
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			if _, err := os.Stat(seen); err == nil {
				break
			}
			time.Sleep(10 * time.Millisecond)
		}
		if _, err := os.Stat(seen); err != nil {
			hookErr = "departure was published before the leader was observed outside"
			return
		}
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait = time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
			if lerr == nil && uerr == nil && lgid == leader.Process.Pid && ugid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not rejoin before the departure was published"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want it back before publish %d", lgid, err, leader.Process.Pid)
	}
	if ugid, err := syscall.Getpgid(unrelated.Process.Pid); err != nil || ugid != leader.Process.Pid {
		t.Fatalf("unrelated pgid = %d, err %v; want %d", ugid, err, leader.Process.Pid)
	}
	descendantMu.Lock()
	if _, stuck := leftLaunchGroup[leader.Process]; !stuck {
		descendantMu.Unlock()
		t.Fatal("published departure did not stop the next scan")
	}
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("unrelated token was committed before the departure was published")
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant proven before the departure was dropped")
	}
	opened := 0
	testOnCapture = func(pid int) {
		if pid == descendant.Process.Pid || pid == unrelated.Process.Pid {
			opened++
		}
	}
	snapshotDescendants(leader)
	if opened != 0 {
		t.Fatalf("second scan opened a raw pid %d times", opened)
	}
	descendantMu.Lock()
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("second scan admitted the entrant after the departure was published")
		}
	}
	descendantMu.Unlock()
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the descendant proven before the departure was not terminated")
	}
	if opened != 0 {
		t.Fatalf("cleanup opened the raw pid again (%d)", opened)
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

// waitPublished has returned for the proven descendant. The next observation
// sees the leader outside before the snapshot is committed, and the pid first
// learned after that boundary is not retained.
func TestStartWaitLinuxOutsideAfterWaitDropsEntrant(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave := dir+"/join", dir+"/leave"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, helper = sys.argv[1], int(sys.argv[2])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
time.sleep(60)
`, leave, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testAfterWaitPublished = nil
		testOnCapture = nil
	})
	if descendant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read before leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	unrelated := exec.Command("python3", "-c", `
import os, time, sys
join = sys.argv[1]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, join)
	unrelated.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := unrelated.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if unrelated.Process != nil {
			_ = unrelated.Process.Kill()
			_, _ = unrelated.Process.Wait()
		}
	})
	if unrelated.Process.Pid <= leader.Process.Pid {
		t.Fatalf("unrelated pid %d is not read after leader %d", unrelated.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		ugid, uerr := syscall.Getpgid(unrelated.Process.Pid)
		if derr == nil && lerr == nil && uerr == nil && dgid == leader.Process.Pid && lgid == leader.Process.Pid && ugid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	if ugid, err := syscall.Getpgid(unrelated.Process.Pid); err != nil || ugid != leader.Process.Pid {
		t.Fatalf("unrelated pgid = %d, err %v; want %d", ugid, err, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testAfterWaitPublished = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid != leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not leave after the publication wait"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid == leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want it outside the launch group", lgid, err)
	}
	descendantMu.Lock()
	if _, stuck := leftLaunchGroup[leader.Process]; !stuck {
		descendantMu.Unlock()
		t.Fatal("outside observation after the wait did not stop the next scan")
	}
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == unrelated.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("gap token stayed in the retained set after the outside observation")
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant proven before the outside observation was dropped")
	}
	opened := 0
	testOnCapture = func(pid int) {
		if pid == descendant.Process.Pid || pid == unrelated.Process.Pid {
			opened++
		}
	}
	snapshotDescendants(leader)
	if opened != 0 {
		t.Fatalf("second scan opened a raw pid %d times", opened)
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the proven descendant was not terminated")
	}
	if opened != 0 {
		t.Fatalf("cleanup opened the raw pid again (%d)", opened)
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(unrelated.Process.Pid, 0); err != nil {
		t.Fatalf("unrelated pid %d was signaled: %v", unrelated.Process.Pid, err)
	}
}

// The first candidate is accepted while an inside publication advances
// publishedSeq and an overlapping read has already seen the leader outside
// but has not stored that result. That candidate is removed. A later
// descendant whose overlapping reads still see the leader inside is kept.
func TestStartWaitLinuxFirstCandidateUnpublishedOutsideDropsEntrant(t *testing.T) {
	helper := exec.Command("sleep", "30")
	helper.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := helper.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		_ = helper.Process.Kill()
		_, _ = helper.Process.Wait()
	})
	dir := t.TempDir()
	join, leave, rejoin := dir+"/join", dir+"/leave", dir+"/rejoin"
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = reader.Close() })
	entrant := exec.Command("python3", "-c", `
import os, time, sys
join = sys.argv[1]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
time.sleep(60)
`, join)
	entrant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	if err := entrant.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if entrant.Process != nil {
			_ = entrant.Process.Kill()
			_, _ = entrant.Process.Wait()
		}
	})
	leader := exec.Command("python3", "-c", `
import os, time, sys
leave, rejoin, helper = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(leave):
    time.sleep(0.02)
os.setpgid(0, helper)
while not os.path.exists(rejoin):
    time.sleep(0.02)
os.setpgid(0, os.getpid())
time.sleep(60)
`, leave, rejoin, strconv.Itoa(helper.Process.Pid))
	configureProcAttr(leader)
	if err := leader.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if leader.Process != nil {
			_ = leader.Process.Kill()
			_, _ = leader.Process.Wait()
		}
		testBeforeOverlapRead = nil
		testBeforePublishOutside = nil
		testOnCapture = nil
	})
	if entrant.Process.Pid >= leader.Process.Pid {
		t.Fatalf("entrant pid %d is not the first candidate before leader %d", entrant.Process.Pid, leader.Process.Pid)
	}
	descendant := exec.Command("python3", "-c", `
import os, time, sys
join, leave = sys.argv[1], sys.argv[2]
while True:
    try:
        leader = int(open(join).read().strip())
        break
    except Exception:
        time.sleep(0.02)
os.setpgid(0, leader)
while not os.path.exists(leave):
    time.sleep(0.02)
time.sleep(60)
`, join, leave)
	descendant.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	descendant.ExtraFiles = []*os.File{writer}
	if err := descendant.Start(); err != nil {
		t.Fatal(err)
	}
	_ = writer.Close()
	t.Cleanup(func() {
		if descendant.Process != nil {
			_ = descendant.Process.Kill()
			_, _ = descendant.Process.Wait()
		}
	})
	if descendant.Process.Pid <= leader.Process.Pid {
		t.Fatalf("descendant pid %d is not read after leader %d", descendant.Process.Pid, leader.Process.Pid)
	}
	if err := os.WriteFile(join, []byte(strconv.Itoa(leader.Process.Pid)), 0o644); err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		egid, eerr := syscall.Getpgid(entrant.Process.Pid)
		dgid, derr := syscall.Getpgid(descendant.Process.Pid)
		lgid, lerr := syscall.Getpgid(leader.Process.Pid)
		if eerr == nil && derr == nil && lerr == nil && egid == leader.Process.Pid && dgid == leader.Process.Pid && lgid == leader.Process.Pid {
			break
		}
		time.Sleep(10 * time.Millisecond)
	}
	if egid, err := syscall.Getpgid(entrant.Process.Pid); err != nil || egid != leader.Process.Pid {
		t.Fatalf("entrant pgid = %d, err %v; want %d", egid, err, leader.Process.Pid)
	}
	if dgid, err := syscall.Getpgid(descendant.Process.Pid); err != nil || dgid != leader.Process.Pid {
		t.Fatalf("descendant pgid = %d, err %v; want %d", dgid, err, leader.Process.Pid)
	}
	if err := afterProcessStart(leader); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		descendantMu.Lock()
		ids := descendantIDs[leader.Process]
		delete(descendantIDs, leader.Process)
		direct := directChild[leader.Process]
		delete(directChild, leader.Process)
		delete(reapReady, leader.Process)
		delete(killClaim, leader.Process)
		delete(leftLaunchGroup, leader.Process)
		descendantMu.Unlock()
		for _, id := range ids {
			closeProcIdentity(id)
		}
		closeProcIdentity(direct)
	})
	var hookErr string
	testBeforeOverlapRead = func() {
		if err := os.WriteFile(leave, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid != leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not leave before the overlapping read"
	}
	testBeforePublishOutside = func() {
		if err := os.WriteFile(rejoin, []byte("x"), 0o644); err != nil {
			hookErr = err.Error()
			return
		}
		wait := time.Now().Add(3 * time.Second)
		for time.Now().Before(wait) {
			lgid, lerr := syscall.Getpgid(leader.Process.Pid)
			if lerr == nil && lgid == leader.Process.Pid {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		hookErr = "leader did not rejoin before the outside result was stored"
	}
	snapshotDescendants(leader)
	if hookErr != "" {
		t.Fatal(hookErr)
	}
	if lgid, err := syscall.Getpgid(leader.Process.Pid); err != nil || lgid != leader.Process.Pid {
		t.Fatalf("leader pgid = %d, err %v; want it back inside %d", lgid, err, leader.Process.Pid)
	}
	descendantMu.Lock()
	found := false
	for _, id := range descendantIDs[leader.Process] {
		if id.pid == entrant.Process.Pid {
			descendantMu.Unlock()
			t.Fatal("first candidate stayed in the retained set after an unpublished outside read")
		}
		if id.pid == descendant.Process.Pid && id.pgid == leader.Process.Pid && platformCaptured(id) {
			found = true
		}
	}
	descendantMu.Unlock()
	if !found {
		t.Fatal("descendant accepted while the leader was inside was dropped")
	}
	opened := 0
	testOnCapture = func(pid int) {
		if pid == entrant.Process.Pid || pid == descendant.Process.Pid {
			opened++
		}
	}
	snapshotDescendants(leader)
	if opened != 0 {
		t.Fatalf("second scan opened a raw pid %d times", opened)
	}
	eof := make(chan struct{})
	go func() {
		_, _ = io.Copy(io.Discard, reader)
		close(eof)
	}()
	cleanupDescendants(leader)
	select {
	case <-eof:
	case <-time.After(3 * time.Second):
		t.Fatal("reader blocked; the descendant accepted inside the group was not terminated")
	}
	if opened != 0 {
		t.Fatalf("cleanup opened the raw pid again (%d)", opened)
	}
	if directChildState(leader.Process.Pid) != childRunning {
		t.Fatalf("cleanup rewrote the direct child state to %v", directChildState(leader.Process.Pid))
	}
	if err := syscall.Kill(entrant.Process.Pid, 0); err != nil {
		t.Fatalf("first candidate pid %d was signaled: %v", entrant.Process.Pid, err)
	}
}
