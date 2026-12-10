package oscommands

import (
	"context"
	"errors"
	"io"
	"runtime"
	"sync"
	"testing"
	"time"
)

func TestStartWaitUnreapedExit128NotCanceled(t *testing.T) {
	release := make(chan struct{})
	entered := make(chan struct{})
	var once sync.Once
	prev := testBeforeProcessWait
	testBeforeProcessWait = func() {
		once.Do(func() { close(entered) })
		<-release
	}
	t.Cleanup(func() {
		testBeforeProcessWait = prev
		select {
		case <-release:
		default:
			close(release)
		}
	})
	ctx, cancel := context.WithCancel(context.Background())
	spec := CmdSpec{Timeout: -1}
	if runtime.GOOS == "windows" {
		spec.Program = "cmd"
		spec.Args = []string{"/c", "exit 128"}
	} else {
		spec.Program = "sh"
		spec.Args = []string{"-c", "exit 128"}
	}
	started, err := NewExecRunner().Start(ctx, spec)
	if err != nil {
		t.Fatal(err)
	}
	go func() { _, _ = io.Copy(io.Discard, started.Stdout) }()
	go func() { _, _ = io.Copy(io.Discard, started.Stderr) }()
	select {
	case <-entered:
	case <-time.After(2 * time.Second):
		t.Fatal("process wait was not held before the reap")
	}
	time.Sleep(200 * time.Millisecond)
	cancel()
	time.Sleep(50 * time.Millisecond)
	close(release)
	code, err := started.Wait()
	if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("unreaped exit 128 was reported as %v", err)
	}
	if err != nil || code != 128 {
		t.Fatalf("result = %d, %v; want exit 128", code, err)
	}
}
