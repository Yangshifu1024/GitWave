//go:build unix

package oscommands

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync/atomic"
	"syscall"
	"testing"
	"time"
)

func TestExecRunnerWrappedStdinEOFIsSourceFailure(t *testing.T) {
	res, err := NewExecRunner().Run(context.Background(), CmdSpec{
		Program: "/bin/sh",
		Args:    []string{"-c", "exit 0"},
		Stdin:   wrappedEOFReader{},
		Timeout: 5 * time.Second,
	})
	if res.ExitCode == 0 || err == nil {
		t.Fatalf("exit=%d err=%v", res.ExitCode, err)
	}
	if !errors.Is(err, io.EOF) || !strings.Contains(err.Error(), "source") {
		t.Fatalf("exit=%d err=%v", res.ExitCode, err)
	}
}

func TestExecRunnerStdinClassifyCancelWins(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	res, err := NewExecRunner().Run(ctx, CmdSpec{
		Program: "/bin/sh",
		Args:    []string{"-c", "exit 0"},
		Stdin:   cancelOnInspectReader{cancel: cancel},
		Timeout: 5 * time.Second,
	})
	if res.ExitCode == 0 || !errors.Is(err, context.Canceled) {
		t.Fatalf("exit=%d err=%v", res.ExitCode, err)
	}
}

type wrappedEOFReader struct{}

func (wrappedEOFReader) Read([]byte) (int, error) {
	return 0, fmt.Errorf("source: %w", io.EOF)
}

// cancelOnInspectReader cancels when its error is classified with Is or As.
type cancelOnInspectReader struct {
	cancel context.CancelFunc
}

func (r cancelOnInspectReader) Read([]byte) (int, error) { return 0, r }

func (cancelOnInspectReader) Error() string { return "source: cancel" }

func (r cancelOnInspectReader) Is(error) bool {
	r.cancel()
	return false
}

func (r cancelOnInspectReader) As(any) bool {
	r.cancel()
	return false
}

func TestExecRunnerEmptyEnvDoesNotInherit(t *testing.T) {
	parentPath := os.Getenv("PATH")
	if parentPath == "" {
		t.Fatal("PATH is empty")
	}
	runner := NewExecRunner()
	ctx := context.Background()
	run := func(env []string) string {
		t.Helper()
		res, err := runner.Run(ctx, CmdSpec{
			Program: "/usr/bin/env",
			Env:     env,
			Timeout: 5 * time.Second,
		})
		if err != nil || res.ExitCode != 0 {
			t.Fatalf("env=%#v exit=%d err=%v stderr=%s", env, res.ExitCode, err, res.Stderr)
		}
		return string(res.Stdout)
	}

	inherited := run(nil)
	if !strings.Contains(inherited, "PATH="+parentPath) {
		t.Fatalf("nil env did not inherit PATH:\n%s", inherited)
	}

	cleared := run([]string{})
	if cleared != "" {
		t.Fatalf("empty env inherited parent: %q", cleared)
	}

	only := run([]string{"FOO=only"})
	if strings.TrimRight(only, "\n") != "FOO=only" || strings.Contains(only, parentPath) {
		t.Fatalf("non-empty env = %q", only)
	}
}

func TestExecRunnerCancelDuringDrainKillsGrandchild(t *testing.T) {
	prevWait := testAfterWaitChosen
	prevDrain := testBeforeSuccessDrain
	prevHook := testPostSelectHook
	var postSelect atomic.Bool
	t.Cleanup(func() {
		testAfterWaitChosen = prevWait
		testBeforeSuccessDrain = prevDrain
		testPostSelectHook = prevHook
	})

	dir := t.TempDir()
	pidFile := filepath.Join(dir, "grandchild")
	t.Cleanup(func() { killGrandchildPID(pidFile) })

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	testBeforeSuccessDrain = cancel
	testPostSelectHook = func() { postSelect.Store(true) }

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
	if postSelect.Load() {
		t.Fatal("drain cancel ran the post-select branch")
	}

	pid := readGrandchildPID(t, pidFile)
	deadline := time.Now().Add(time.Second)
	for {
		cleaned, err := grandchildCleaned(pid)
		if err != nil {
			t.Fatal(err)
		}
		if cleaned {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("grandchild %d still alive after cancel", pid)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

// grandchildCleaned reports whether pid is gone or a zombie. signal 0
// returning ESRCH means the pid is gone. A ps failure while the pid still
// exists is returned. A state beginning with Z, or an empty state from a
// successful ps, is cleaned. S, R, I, and U are still alive.
func grandchildCleaned(pid int) (bool, error) {
	if errors.Is(syscall.Kill(pid, 0), syscall.ESRCH) {
		return true, nil
	}
	out, psErr := exec.Command("ps", "-o", "state=", "-p", strconv.Itoa(pid)).Output()
	if psErr != nil {
		if errors.Is(syscall.Kill(pid, 0), syscall.ESRCH) {
			return true, nil
		}
		return false, psErr
	}
	state := strings.TrimSpace(string(out))
	return state == "" || strings.HasPrefix(state, "Z"), nil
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
