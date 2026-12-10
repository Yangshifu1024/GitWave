//go:build unix

package oscommands

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"
)

func TestExecRunnerCancelDuringDrainKillsGrandchild(t *testing.T) {
	prevWait := testAfterWaitChosen
	prevDrain := testBeforeSuccessDrain
	t.Cleanup(func() {
		testAfterWaitChosen = prevWait
		testBeforeSuccessDrain = prevDrain
	})

	dir := t.TempDir()
	pidFile := filepath.Join(dir, "grandchild")
	t.Cleanup(func() { killGrandchildPID(pidFile) })

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	testBeforeSuccessDrain = cancel

	start := time.Now()
	res, err := NewExecRunner().Run(ctx, CmdSpec{
		Program: "sh",
		Args:    []string{"-c", `sleep 60 & echo $! > "$1"`, "sh", pidFile},
	})
	elapsed := time.Since(start)
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("err = %v, want context.Canceled", err)
	}
	if res.ExitCode != -1 {
		t.Fatalf("ExitCode = %d, want -1", res.ExitCode)
	}
	if elapsed > 2*time.Second {
		t.Fatalf("cancel during drain took %v, want under 2s", elapsed)
	}

	pid := readGrandchildPID(t, pidFile)
	deadline := time.Now().Add(time.Second)
	for {
		killErr := syscall.Kill(pid, 0)
		if killErr != nil {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("grandchild %d still alive after cancel", pid)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func readGrandchildPID(t *testing.T, path string) int {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read grandchild pid: %v", err)
	}
	pid, err := strconv.Atoi(strings.TrimSpace(string(data)))
	if err != nil || pid <= 0 {
		t.Fatalf("grandchild pid %q: %v", data, err)
	}
	return pid
}

func killGrandchildPID(path string) {
	data, err := os.ReadFile(path)
	if err != nil {
		return
	}
	pid, err := strconv.Atoi(strings.TrimSpace(string(data)))
	if err != nil || pid <= 0 {
		return
	}
	_ = syscall.Kill(pid, syscall.SIGKILL)
}
