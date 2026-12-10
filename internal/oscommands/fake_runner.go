package oscommands

import (
	"context"
	"fmt"
	"io"
	"sync"
)

// ScriptedResponse defines a canned response for FakeRunner.
type ScriptedResponse struct {
	Match  func(spec CmdSpec) bool
	Result Result
	Err    error
	Once   bool
	used   bool
}

// FakeRunner is a thread-safe CmdRunner double for L2 unit tests.
type FakeRunner struct {
	mu        sync.Mutex
	Responses []ScriptedResponse
	Recorded  []CmdSpec
}

// NewFakeRunner creates a FakeRunner with optional pre-registered responses.
func NewFakeRunner(responses ...ScriptedResponse) *FakeRunner {
	return &FakeRunner{Responses: responses}
}

// On registers a scripted response for commands matching predicate.
func (f *FakeRunner) On(match func(spec CmdSpec) bool, res Result, err error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.Responses = append(f.Responses, ScriptedResponse{
		Match:  match,
		Result: res,
		Err:    err,
	})
}

func (f *FakeRunner) Run(ctx context.Context, spec CmdSpec) (Result, error) {
	if ctx != nil && ctx.Err() != nil {
		return Result{ExitCode: -1}, ctx.Err()
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	f.Recorded = append(f.Recorded, spec)
	for i := range f.Responses {
		r := &f.Responses[i]
		if r.Once && r.used {
			continue
		}
		if r.Match == nil || r.Match(spec) {
			r.used = true
			return r.Result, r.Err
		}
	}
	return Result{ExitCode: -1}, fmt.Errorf("unexpected command in FakeRunner: %s %v", spec.Program, spec.Args)
}

func (f *FakeRunner) Start(ctx context.Context, spec CmdSpec) (*StartedCmd, error) {
	res, err := f.Run(ctx, spec)
	outR, outW := io.Pipe()
	errR, errW := io.Pipe()
	go func() {
		if len(res.Stdout) > 0 {
			_, _ = outW.Write(res.Stdout)
		}
		_ = outW.Close()
	}()
	go func() {
		if len(res.Stderr) > 0 {
			_, _ = errW.Write(res.Stderr)
		}
		_ = errW.Close()
	}()
	return &StartedCmd{
		Stdout: outR,
		Stderr: errR,
		Wait: func() (int, error) {
			return res.ExitCode, err
		},
	}, nil
}

func (f *FakeRunner) RunStream(ctx context.Context, spec CmdSpec, stdout, stderr io.Writer) (int, error) {
	res, err := f.Run(ctx, spec)
	if stdout != nil && len(res.Stdout) > 0 {
		_, _ = stdout.Write(res.Stdout)
	}
	if stderr != nil && len(res.Stderr) > 0 {
		_, _ = stderr.Write(res.Stderr)
	}
	return res.ExitCode, err
}

// RecordedSpecs returns a snapshot copy of all recorded CmdSpecs.
func (f *FakeRunner) RecordedSpecs() []CmdSpec {
	f.mu.Lock()
	defer f.mu.Unlock()
	out := make([]CmdSpec, len(f.Recorded))
	copy(out, f.Recorded)
	return out
}
