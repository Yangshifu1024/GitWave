//go:build linux

package oscommands

import (
	"os/exec"
	"syscall"
	"testing"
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
	if !ok || got.handle <= 0 {
		t.Fatal("original pidfd was not captured")
	}
	t.Cleanup(func() { closeProcIdentity(got) })
	live, ok := pidfdLivePID(got.handle)
	if !ok || live != original.Process.Pid || got.handle == replFD || got.pgid != before.pgid || got.pid != before.pid {
		t.Fatalf("captured %+v live %d ok %v replacement fd %d previous %+v", got, live, ok, replFD, before)
	}
	if err := deliverSignal(got); err != nil {
		t.Fatal(err)
	}
	if err := syscall.Kill(replacement.Process.Pid, 0); err != nil {
		t.Fatalf("replacement pidfd was signaled: %v", err)
	}
}
