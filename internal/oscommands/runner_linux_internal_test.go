//go:build linux

package oscommands

import (
	"bufio"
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
