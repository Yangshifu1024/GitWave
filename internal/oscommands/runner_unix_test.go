//go:build unix

package oscommands_test

import (
	"context"
	"errors"
	"io"
	"os"
	"os/exec"
	"syscall"
	"testing"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestStartWaitKeepsSignalIfAlreadyReaped(t *testing.T) {
	runner := oscommands.NewExecRunner()
	stdinR, stdinW, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = stdinW.Close() }()
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	started, err := runner.Start(ctx, oscommands.CmdSpec{
		Program: "sh",
		Args:    []string{"-c", "sleep 30"},
		Stdin:   stdinR,
		Timeout: -1,
	})
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	if err := syscall.Kill(started.Pid, syscall.SIGTERM); err != nil {
		t.Fatal(err)
	}
	time.Sleep(300 * time.Millisecond)
	cancel()
	time.Sleep(50 * time.Millisecond)
	_ = stdinW.Close()
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("already reaped SIGTERM was reported as %v", err)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatalf("code=%d err=%v, want the SIGTERM status", code, err)
	}
	status, ok := exitErr.Sys().(syscall.WaitStatus)
	if !ok || status.Signal() != syscall.SIGTERM {
		t.Fatalf("status = %#v, want SIGTERM", exitErr.Sys())
	}
}
