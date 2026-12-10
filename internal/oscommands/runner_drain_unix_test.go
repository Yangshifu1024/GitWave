//go:build unix

package oscommands

import (
	"context"
	"errors"
	"os"
	"os/exec"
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
	prevFlag := testPostSelectCanceled
	t.Cleanup(func() {
		testAfterWaitChosen = prevWait
		testBeforeSuccessDrain = prevDrain
		testPostSelectCanceled = prevFlag
	})

	dir := t.TempDir()
	pidFile := filepath.Join(dir, "grandchild")
	t.Cleanup(func() { killGrandchildPID(pidFile) })

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	testBeforeSuccessDrain = cancel
	testPostSelectCanceled = false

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
	if testPostSelectCanceled {
		t.Fatal("drain cancel ran the post-select branch")
	}

	pid := readGrandchildPID(t, pidFile)
	deadline := time.Now().Add(time.Second)
	for {
		if grandchildCleaned(pid) {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("grandchild %d still alive after cancel", pid)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

// grandchildCleaned reports whether pid is gone or a zombie. A live state
// such as S, R, I, or U is still running. signal 0 is not used: a zombie
// still accepts it.
func grandchildCleaned(pid int) bool {
	out, err := exec.Command("ps", "-o", "state=", "-p", strconv.Itoa(pid)).Output()
	if err != nil {
		return true
	}
	state := strings.TrimSpace(string(out))
	return state == "" || strings.HasPrefix(state, "Z")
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
