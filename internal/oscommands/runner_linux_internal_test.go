//go:build linux

package oscommands

import (
	"os/exec"
	"syscall"
	"testing"
	"time"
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
