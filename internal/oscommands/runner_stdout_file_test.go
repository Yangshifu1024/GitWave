package oscommands_test

import (
	"bytes"
	"context"
	"io"
	"os"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/oscommands"
)

func TestExecRunnerDirectStdout(t *testing.T) {
	const child = "GITWAVE_DIRECT_STDOUT_TEST_CHILD"
	const output = "direct stdout\n"
	if os.Getenv(child) == "1" {
		if _, err := io.WriteString(os.Stdout, output); err != nil {
			os.Exit(1)
		}
		os.Exit(0)
	}
	program, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	r, w, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	defer func() {
		_ = w.Close()
		_ = r.Close()
	}()
	spec := oscommands.CmdSpec{
		Program:    program,
		Args:       []string{"-test.run=^TestExecRunnerDirectStdout$"},
		Env:        oscommands.MergeEnv(os.Environ(), child+"=1"),
		StdoutFile: w,
	}
	var fallback bytes.Buffer
	runner := oscommands.NewExecRunner()
	code, err := runner.RunStream(context.Background(), spec, &fallback, nil)
	if err != nil || code != 0 || fallback.Len() != 0 {
		t.Fatalf("direct stdout: code=%d err=%v fallback=%q", code, err, fallback.String())
	}
	if err := w.Close(); err != nil {
		t.Fatalf("runner closed the caller's pipe: %v", err)
	}
	data, err := io.ReadAll(r)
	if err != nil || string(data) != output {
		t.Fatalf("direct stdout: got %q err=%v, want %q", data, err, output)
	}
	if code, err := runner.RunStream(context.Background(), spec, nil, nil); err == nil && code == 0 {
		t.Fatal("run with closed stdout succeeded")
	}
}
