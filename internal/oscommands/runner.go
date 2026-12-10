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
	// Start launches spec and returns its pipes. The caller reads Stdout to EOF.
	// Canceling ctx kills the process. Unlike RunStream, Start does not apply
	// the drain grace that closes a blocked stdout copy.
	Start(ctx context.Context, spec CmdSpec) (*StartedCmd, error)
}

// StartedCmd is a running process whose output the caller owns until EOF.
type StartedCmd struct {
	Stdout io.ReadCloser
	Stderr io.ReadCloser
	Pid    int
	Wait   func() (int, error)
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
	armSuspendedStart(cmd)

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

	if err := cmd.Start(); err != nil {
		_ = outR.Close()
		_ = outW.Close()
		_ = errR.Close()
		_ = errW.Close()
		return -1, err
	}
	if err := afterProcessStart(cmd); err != nil {
		_ = outR.Close()
		_ = outW.Close()
		_ = errR.Close()
		_ = errW.Close()
		return -1, err
	}
	defer releaseStartedProcess(cmd)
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
		// Snapshot descendants before this wait reaps the leader. A reap in
		// the middle of the group enumeration can capture reused pids.
		noteExitedChild(cmd)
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
		_ = killProcessTree(cmd)
		waitErr = <-waitDone
	}

	if killed {
		// Force pipes closed on our side if a detached grandchild still holds them,
		// and wait briefly for drain goroutines to exit cleanly.
		_ = outR.Close()
		_ = errR.Close()
		joinDrainTimeout(outDone, outR, 500*time.Millisecond)
		joinDrainTimeout(errDone, errR, 500*time.Millisecond)
		return -1, runCtx.Err()
	}

	joinDrainTimeout(outDone, outR, DrainJoinGrace)
	joinDrainTimeout(errDone, errR, DrainJoinGrace)

	if waitErr != nil {
		var exitErr *exec.ExitError
		if errors.As(waitErr, &exitErr) {
			return exitErr.ExitCode(), nil
		}
		return -1, waitErr
	}
	return 0, nil
}

// Start runs spec without draining stdout. The returned pipes stay open until
// the caller finishes reading or the process is killed.
func (r *ExecRunner) Start(ctx context.Context, spec CmdSpec) (*StartedCmd, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	runCtx := ctx
	var cancel context.CancelFunc
	if spec.Timeout == 0 {
		runCtx, cancel = context.WithTimeout(ctx, DefaultTimeout)
	} else if spec.Timeout > 0 {
		runCtx, cancel = context.WithTimeout(ctx, spec.Timeout)
	}
	if err := runCtx.Err(); err != nil {
		if cancel != nil {
			cancel()
		}
		return nil, err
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
	armSuspendedStart(cmd)

	outR, outW, err := os.Pipe()
	if err != nil {
		if cancel != nil {
			cancel()
		}
		return nil, err
	}
	errR, errW, err := os.Pipe()
	if err != nil {
		_ = outR.Close()
		_ = outW.Close()
		if cancel != nil {
			cancel()
		}
		return nil, err
	}
	cmd.Stdout = outW
	cmd.Stderr = errW
	if err := cmd.Start(); err != nil {
		_ = outR.Close()
		_ = outW.Close()
		_ = errR.Close()
		_ = errW.Close()
		if cancel != nil {
			cancel()
		}
		return nil, err
	}
	if err := afterProcessStart(cmd); err != nil {
		_ = outR.Close()
		_ = outW.Close()
		_ = errR.Close()
		_ = errW.Close()
		if cancel != nil {
			cancel()
		}
		return nil, err
	}
	_ = outW.Close()
	_ = errW.Close()

	exited := make(chan struct{})
	waitCh := make(chan error, 1)
	// killSettled closes after the cancellation watcher has either killed the
	// original process or decided not to. Wait reads issuedKill only after that.
	killSettled := make(chan struct{})
	var finishMu sync.Mutex
	finished := false
	// issuedKill is set only after a kill of the direct child itself succeeds.
	// A group signal that reaches only a descendant, or a later lookup of the
	// child's old PID, does not count. Exit code 1 by itself is not a kill.
	issuedKill := false
	waitReturned := make(chan struct{})
	go func() {
		runTestBeforeProcessWait()
		noteExitedChild(cmd)
		err := cmd.Wait()
		finishMu.Lock()
		finished = true
		finishMu.Unlock()
		waitCh <- err
		close(exited)
	}()
	go func() {
		select {
		case <-runCtx.Done():
			if originalProcessLive(&finishMu, &finished, cmd) && testBeforeCancellationKill != nil {
				testBeforeCancellationKill(cmd)
			}
			// On Unix a nil kill is not proof the captured child was alive.
			// issuedKill follows the platform claim, not that nil by itself.
			err := killProcessTree(cmd)
			if cancellationKillClaimed(cmd, err) {
				finishMu.Lock()
				issuedKill = true
				finishMu.Unlock()
			}
			close(killSettled)
		case <-exited:
			close(killSettled)
			// Cancellation after the reap still owns descendant cleanup.
			// This does not wait for the caller to reach Wait.
			select {
			case <-runCtx.Done():
				cleanupDescendants(cmd)
			case <-waitReturned:
			}
		}
	}()
	var (
		once     sync.Once
		waitDone = make(chan struct{})
		code     int
		waitErr  error
	)
	return &StartedCmd{
		Stdout: outR,
		Stderr: errR,
		Pid:    cmd.Process.Pid,
		Wait: func() (int, error) {
			once.Do(func() {
				err := <-waitCh
				<-killSettled
				if runCtx.Err() != nil {
					// Also clean here so a caller that does Wait cannot miss
					// it. Cancellation does not depend on this call.
					cleanupDescendants(cmd)
				}
				releaseStartedProcess(cmd)
				finishMu.Lock()
				wasKilled := issuedKill && endedByCancellationKill(err)
				finishMu.Unlock()
				ctxErr := runCtx.Err()
				if cancel != nil {
					cancel()
				}
				code, waitErr = classifyStartedWait(err, wasKilled, ctxErr)
				close(waitDone)
				close(waitReturned)
			})
			<-waitDone
			return code, waitErr
		},
	}, nil
}

// originalProcessLive reports whether the process Start created is still
// running and has not yet been reaped. The check is not done while holding
// finishMu across the kill.
func originalProcessLive(finishMu *sync.Mutex, finished *bool, cmd *exec.Cmd) bool {
	finishMu.Lock()
	already := *finished
	finishMu.Unlock()
	return !already && processStillRunning(cmd)
}

// errNoProcess is returned when a kill has no original process handle to end.
var errNoProcess = errors.New("oscommands: no process to kill")

// errProcessExited is returned when the direct child had already exited, so
// this kill did not end it.
var errProcessExited = errors.New("oscommands: process already exited")

// testBeforeProcessWait, when set by a test, runs before the child is reaped.
var testBeforeProcessWait func()

// testHookMu covers the test hooks that a Start goroutine reads while the
// next test stores a new hook.
var testHookMu sync.Mutex

func swapTestBeforeProcessWait(fn func()) func() {
	testHookMu.Lock()
	prev := testBeforeProcessWait
	testBeforeProcessWait = fn
	testHookMu.Unlock()
	return prev
}

func runTestBeforeProcessWait() {
	testHookMu.Lock()
	fn := testBeforeProcessWait
	testHookMu.Unlock()
	if fn != nil {
		fn()
	}
}

// testBeforeCancellationKill, when set by a test, runs after the liveness
// probe and before the direct child is killed. Production leaves it nil.
var testBeforeCancellationKill func(cmd *exec.Cmd)

// testBeforeDirectSignal, when set by a test, runs after the direct child
// still looks alive and before the cancellation signal. Production leaves it nil.
var testBeforeDirectSignal func(cmd *exec.Cmd)

// testOnGroupSignal, when set by a test, observes a process-group signal
// made while the direct child still holds that group id.
var testOnGroupSignal func(pid int)

// testAfterFinalProbe, when set by a test, runs after the direct child was
// seen alive so a later signal can win before classification.
var testAfterFinalProbe func(cmd *exec.Cmd)

// classifyStartedWait reports the termination that actually ended the child.
// killed is true only when the cancellation kill is the status Wait observed,
// including Windows reporting that kill as exit 1. Any other status is kept.
func classifyStartedWait(waitErr error, killed bool, ctxErr error) (int, error) {
	if killed && ctxErr != nil {
		return -1, ctxErr
	}
	if waitErr == nil {
		return 0, nil
	}
	var exitErr *exec.ExitError
	if errors.As(waitErr, &exitErr) {
		if exitErr.ExitCode() >= 0 {
			return exitErr.ExitCode(), nil
		}
		return exitErr.ExitCode(), exitErr
	}
	return -1, waitErr
}

func joinDrainTimeout(done <-chan struct{}, pipe io.Closer, grace time.Duration) {
	timer := time.NewTimer(grace)
	defer timer.Stop()
	select {
	case <-done:
	case <-timer.C:
		slog.Warn("pipe drain still active after child exit; detaching")
		_ = pipe.Close()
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
	_ = killProcessTree(cmd)
}
