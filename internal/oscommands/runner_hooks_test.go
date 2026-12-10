package oscommands

import (
	"context"
	"errors"
	"runtime"
	"testing"
)

func TestExecRunnerPostSelectCancelDoesNotSucceed(t *testing.T) {
	prevWait := testAfterWaitChosen
	prevDrain := testBeforeSuccessDrain
	prevFlag := testPostSelectCanceled
	t.Cleanup(func() {
		testAfterWaitChosen = prevWait
		testBeforeSuccessDrain = prevDrain
		testPostSelectCanceled = prevFlag
	})

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	testAfterWaitChosen = cancel
	testPostSelectCanceled = false

	res, err := NewExecRunner().Run(ctx, fastExitSpec())
	if !testPostSelectCanceled {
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
