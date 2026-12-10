package oscommands

import (
	"bytes"
	"context"
	"errors"
	"io"
	"log/slog"
	"os"
	"os/exec"
	"runtime"
	"strings"
	"sync"
	"time"
)

const (
	// DefaultTimeout is applied when CmdSpec.Timeout == 0.
	DefaultTimeout = 30 * time.Second
	// DrainJoinGrace bounds how long we wait for stdout/stderr drain goroutines
	// after the direct child exits, preventing hangs from daemonized grandchildren.
	DrainJoinGrace = 5 * time.Second
)

// CmdRunner abstracts process execution so gitcli can be tested with FakeRunner.
type CmdRunner interface {
	Run(ctx context.Context, spec CmdSpec) (Result, error)
	RunStream(ctx context.Context, spec CmdSpec, stdout, stderr io.Writer) (exitCode int, err error)
}

// CmdSpec describes an external process invocation.
type CmdSpec struct {
	Dir           string
	Program       string
	Args          []string
	Env           []string
	Stdin         io.Reader
	Timeout       time.Duration
	LogRedactions []string
}

// Result holds buffered process outputs and timing.
type Result struct {
	Stdout   []byte
	Stderr   []byte
	ExitCode int
	Duration time.Duration
}

// ExecRunner executes commands via os/exec with process-tree cleanup and pipe draining.
type ExecRunner struct{}

// NewExecRunner returns a production CmdRunner backed by os/exec.
func NewExecRunner() *ExecRunner {
	return &ExecRunner{}
}

// testAfterWaitChosen, when non-nil, runs after select takes waitDone while
// killed is still false and before the runCtx.Err check. Tests restore it
// with t.Cleanup and must not call Run or RunStream from the hook.
var testAfterWaitChosen func()

// testBeforeSuccessDrain, when non-nil, runs only on the normal-exit path
// before the post-wait drain. Tests restore it with t.Cleanup and must not
// call Run or RunStream from the hook.
var testBeforeSuccessDrain func()

// testPostSelectCanceled is set only in the branch that sees runCtx.Err after
// waitDone won the select. Drain cancellation must not set it. Tests restore
// it with t.Cleanup.
var testPostSelectCanceled bool

type syncBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *syncBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *syncBuffer) Bytes() []byte {
	b.mu.Lock()
	defer b.mu.Unlock()
	out := make([]byte, b.buf.Len())
	copy(out, b.buf.Bytes())
	return out
}

func (r *ExecRunner) Run(ctx context.Context, spec CmdSpec) (Result, error) {
	var outBuf, errBuf syncBuffer
	start := time.Now()
	code, err := r.RunStream(ctx, spec, &outBuf, &errBuf)
	return Result{
		Stdout:   outBuf.Bytes(),
		Stderr:   errBuf.Bytes(),
		ExitCode: code,
		Duration: time.Since(start),
	}, err
}

func (r *ExecRunner) RunStream(ctx context.Context, spec CmdSpec, stdout, stderr io.Writer) (int, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	runCtx := ctx
	var cancel context.CancelFunc
	if spec.Timeout == 0 {
		runCtx, cancel = context.WithTimeout(ctx, DefaultTimeout)
		defer cancel()
	} else if spec.Timeout > 0 {
		runCtx, cancel = context.WithTimeout(ctx, spec.Timeout)
		defer cancel()
	}

	cmd := exec.Command(spec.Program, spec.Args...)
	if spec.Dir != "" {
		cmd.Dir = spec.Dir
	}
	if len(spec.Env) > 0 {
		cmd.Env = spec.Env
	}
	if spec.Stdin != nil {
		cmd.Stdin = spec.Stdin
	}
	configureProcAttr(cmd)

	outR, outW, err := os.Pipe()
	if err != nil {
		return -1, err
	}
	errR, errW, err := os.Pipe()
	if err != nil {
		_ = outR.Close()
		_ = outW.Close()
		return -1, err
	}
	cmd.Stdout = outW
	cmd.Stderr = errW

	// exec.CommandContext only kills the direct child. Keep the manual tree
	// kill, and refuse to start when the context is already done.
	startErr := runCtx.Err()
	var tree processJob
	if startErr == nil {
		tree, startErr = startCommand(cmd)
	}
	if startErr != nil {
		_ = outR.Close()
		_ = outW.Close()
		_ = errR.Close()
		_ = errW.Close()
		return -1, startErr
	}
	// Closing the job on the success path must not kill detached descendants.
	defer tree.close()
	_ = outW.Close()
	_ = errW.Close()
	defer func() {
		_ = outR.Close()
		_ = errR.Close()
	}()

	drain := func(pipe io.ReadCloser, dst io.Writer) <-chan struct{} {
		done := make(chan struct{})
		go func() {
			defer close(done)
			if dst == nil {
				_, _ = io.Copy(io.Discard, pipe)
			} else {
				_, _ = io.Copy(dst, pipe)
			}
		}()
		return done
	}

	outDone := drain(outR, stdout)
	errDone := drain(errR, stderr)

	waitDone := make(chan error, 1)
	go func() {
		waitDone <- cmd.Wait()
	}()

	var (
		waitErr error
		killed  bool
	)
	select {
	case waitErr = <-waitDone:
	case <-runCtx.Done():
		killed = true
		tree.terminate(cmd)
		waitErr = <-waitDone
	}

	if !killed && testAfterWaitChosen != nil {
		testAfterWaitChosen()
	}
	// waitDone and runCtx.Done() can both be ready. select may deliver the
	// exit in that case; do not report success when the context is already
	// done. terminate still reaches descendants if the direct child has exited.
	if !killed && runCtx.Err() != nil {
		testPostSelectCanceled = true
		killed = true
		tree.terminate(cmd)
	}

	// Close the read ends before waiting so a blocked copy stops and does not
	// start another write to the caller-owned stdout or stderr. ctx.Done is
	// already closed here, so the wait is only the goroutine and the timer.
	finishCanceled := func() (int, error) {
		tree.terminate(cmd)
		_ = outR.Close()
		_ = errR.Close()
		joinDrainGoroutine(outDone, 500*time.Millisecond)
		joinDrainGoroutine(errDone, 500*time.Millisecond)
		return -1, runCtx.Err()
	}

	if killed {
		return finishCanceled()
	}

	if testBeforeSuccessDrain != nil {
		testBeforeSuccessDrain()
	}
	if err := joinDrainTimeout(outDone, outR, DrainJoinGrace, runCtx); err != nil {
		return finishCanceled()
	}
	if err := joinDrainTimeout(errDone, errR, DrainJoinGrace, runCtx); err != nil {
		return finishCanceled()
	}
	if err := runCtx.Err(); err != nil {
		return finishCanceled()
	}

	if waitErr != nil {
		var exitErr *exec.ExitError
		if errors.As(waitErr, &exitErr) {
			return exitErr.ExitCode(), nil
		}
		return -1, waitErr
	}
	return 0, nil
}

// joinDrainTimeout waits for a pipe drain. A finished drain still returns
// ctx.Err() when the context is already done, and a drain that finishes in
// the same instant as cancellation does too. The grace timer detaches and
// returns success only while the context is still active.
func joinDrainTimeout(done <-chan struct{}, pipe io.Closer, grace time.Duration, ctx context.Context) error {
	select {
	case <-done:
		return ctx.Err()
	default:
	}

	timer := time.NewTimer(grace)
	defer timer.Stop()
	select {
	case <-done:
		return ctx.Err()
	case <-ctx.Done():
		return ctx.Err()
	case <-timer.C:
		if err := ctx.Err(); err != nil {
			_ = pipe.Close()
			return err
		}
		slog.Warn("pipe drain still active after child exit; detaching")
		_ = pipe.Close()
		return nil
	}
}

// joinDrainGoroutine waits until a drain goroutine finishes after its read
// end has been closed. The wait is only the goroutine and the timer.
func joinDrainGoroutine(done <-chan struct{}, grace time.Duration) {
	timer := time.NewTimer(grace)
	defer timer.Stop()
	select {
	case <-done:
	case <-timer.C:
		slog.Warn("pipe drain still active after child exit; detaching")
	}
}

// SanitizeLogArgs replaces any sensitive strings in args with "***".
func SanitizeLogArgs(args []string, redactions []string) []string {
	if len(redactions) == 0 {
		return args
	}
	out := make([]string, len(args))
	copy(out, args)
	for i, arg := range out {
		for _, secret := range redactions {
			if secret != "" && bytes.Contains([]byte(arg), []byte(secret)) {
				out[i] = "***"
				break
			}
		}
	}
	return out
}

// EnvValue looks up an environment key in a slice of "K=V" entries.
func EnvValue(env []string, key string) (string, bool) {
	var found string
	var ok bool
	caseInsensitive := runtime.GOOS == "windows"
	for _, entry := range env {
		k, v, hasEq := strings.Cut(entry, "=")
		if !hasEq {
			continue
		}
		matched := k == key
		if caseInsensitive {
			matched = strings.EqualFold(k, key)
		}
		if matched {
			found = v
			ok = true
		}
	}
	return found, ok
}

// MergeEnv overlays overrides onto base, deduplicating keys (last wins).
func MergeEnv(base []string, overrides ...string) []string {
	return mergeEnvLocked(base, overrides)
}

// ConfigureCmd applies platform-specific process attributes (Setpgid on Unix, HideWindow on Windows).
func ConfigureCmd(cmd *exec.Cmd) {
	configureProcAttr(cmd)
}

// KillProcessTree terminates cmd and any descendants spawned in its process group/tree.
func KillProcessTree(cmd *exec.Cmd) {
	killProcessTree(cmd)
}
