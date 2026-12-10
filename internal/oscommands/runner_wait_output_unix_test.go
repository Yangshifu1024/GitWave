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

func TestExecRunnerWaitForOutputCancelsWhileExitedChildIsWaitable(t *testing.T) {
	dir := t.TempDir()
	leaderFile := filepath.Join(dir, "leader")
	grandchildFile := filepath.Join(dir, "grandchild")
	t.Cleanup(func() { killGrandchildPID(grandchildFile) })
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	type outcome struct {
		code int
		err  error
	}
	finished := make(chan outcome, 1)
	go func() {
		code, err := NewExecRunner().RunStream(ctx, CmdSpec{
			Program:       "sh",
			Args:          []string{"-c", `sleep 60 & echo "$!" > "$2"; echo "$$" > "$1"`, "sh", leaderFile, grandchildFile},
			WaitForOutput: true,
		}, nil, nil)
		finished <- outcome{code, err}
	}()

	// The original shell must exit without being reaped while its
	// grandchild still holds the pipe. Its reserved PID anchors the group.
	deadline := time.Now().Add(5 * time.Second)
	var leader int
	for {
		if data, err := os.ReadFile(leaderFile); err == nil {
			pid, err := strconv.Atoi(strings.TrimSpace(string(data)))
			if err == nil && pid > 0 {
				state, err := exec.Command("ps", "-o", "state=", "-p", strconv.Itoa(pid)).Output()
				if err == nil && strings.HasPrefix(strings.TrimSpace(string(state)), "Z") {
					leader = pid
					break
				}
			}
		}
		if time.Now().After(deadline) {
			t.Fatal("exited child did not stay waitable while its output pipe was held open")
		}
		time.Sleep(10 * time.Millisecond)
	}
	grandchild := readGrandchildPID(t, grandchildFile)
	cancel()
	select {
	case got := <-finished:
		if got.code != -1 || !errors.Is(got.err, context.Canceled) {
			t.Fatalf("exit=%d err=%v, want canceled", got.code, got.err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("stream did not return after cancellation")
	}
	if err := syscall.Kill(leader, 0); !errors.Is(err, syscall.ESRCH) {
		t.Fatalf("leader %d was not reaped after cancellation: %v", leader, err)
	}
	deadline = time.Now().Add(2 * time.Second)
	for {
		cleaned, err := grandchildCleaned(grandchild)
		if err != nil {
			t.Fatal(err)
		}
		if cleaned {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("grandchild %d still alive after cancel", grandchild)
		}
		time.Sleep(10 * time.Millisecond)
	}
}
