package oscommands

import (
	"context"
	"errors"
	"runtime"
	"sync/atomic"
	"testing"
)

func TestExecRunnerPostSelectCancelDoesNotSucceed(t *testing.T) {
	prevWait := testAfterWaitChosen
	prevDrain := testBeforeSuccessDrain
	prevHook := testPostSelectHook
	var postSelect atomic.Bool
	t.Cleanup(func() {
		testAfterWaitChosen = prevWait
		testBeforeSuccessDrain = prevDrain
		testPostSelectHook = prevHook
	})

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	testAfterWaitChosen = cancel
	testPostSelectHook = func() { postSelect.Store(true) }

	res, err := NewExecRunner().Run(ctx, fastExitSpec())
	if !postSelect.Load() {
		t.Fatal("post-select cancel branch did not run")
	}
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("err = %v, want context.Canceled", err)
	}
	if res.ExitCode != -1 {
		t.Fatalf("ExitCode = %d, want -1", res.ExitCode)
	}
}

func fastExitSpec() CmdSpec {
	if runtime.GOOS == "windows" {
		return CmdSpec{Program: "cmd", Args: []string{"/c", "exit 0"}}
	}
	return CmdSpec{Program: "sh", Args: []string{"-c", "exit 0"}}
}
