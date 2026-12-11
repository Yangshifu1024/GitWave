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
	// WaitForOutput lets a back-pressured caller drain both pipes to EOF
	// after the child exits. Cancellation still stops the drain.
	WaitForOutput bool

	Dir           string
	Program       string
	Args          []string
	Env           []string
	Stdin         io.Reader
	Timeout       time.Duration
	LogRedactions []string

	// StdoutFile receives child stdout directly instead of the RunStream writer.
	// The caller owns the file and is responsible for closing it.
	StdoutFile *os.File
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

// testPostSelectHook, when non-nil, runs only in the branch that sees
// runCtx.Err after waitDone won the select. Tests restore it with t.Cleanup
// and must not call Run or RunStream from the hook.
var testPostSelectHook func()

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

func (r *ExecRunner) RunStream(ctx context.Context, spec CmdSpec, stdout, stderr io.Writer) (int, error) { //nolint:contextcheck // The public API accepts nil as a background context; non-nil callers retain cancellation.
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
	// nil inherits the parent environment. A non-nil slice, including empty,
	// is the child's environment and must not be turned back into nil.
	if spec.Env != nil {
		cmd.Env = spec.Env
	}
	if spec.Stdin != nil {
		cmd.Stdin = spec.Stdin
	}
	configureProcAttr(cmd)

	if direct := spec.StdoutFile; direct != nil {
		if _, err := direct.Stat(); err != nil {
			if ctxErr := runCtx.Err(); ctxErr != nil {
				return -1, ctxErr
			}
			return -1, err
		}
		cmd.Stdout = direct
	}

	outR, outW, err := os.Pipe()
	if err != nil {
		if ctxErr := runCtx.Err(); ctxErr != nil {
			return -1, ctxErr
		}
		return -1, err
	}
	errR, errW, err := os.Pipe()
	if err != nil {
		_ = outR.Close()
		_ = outW.Close()
		if ctxErr := runCtx.Err(); ctxErr != nil {
			return -1, ctxErr
		}
		return -1, err
	}
	if cmd.Stdout == nil {
		cmd.Stdout = outW
	}
	cmd.Stderr = errW

	// exec.CommandContext only kills the direct child. Keep the manual tree
	// kill, and refuse to start when the context is already done.
	startErr := runCtx.Err()
	var tree processJob
	if startErr == nil {
		tree, startErr = startCommand(runCtx, cmd)
	}
	if startErr != nil {
		_ = outR.Close()
		_ = outW.Close()
		_ = errR.Close()
		_ = errW.Close()
		if err := runCtx.Err(); err != nil {
			return -1, err
		}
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
			copyUntilCancel(runCtx, pipe, dst)
		}()
		return done
	}

	outDone := drain(outR, stdout)
	errDone := drain(errR, stderr)

	if spec.WaitForOutput {
		// Keep the child PID reserved until the back-pressured pipes reach
		// EOF. If canceled, signal its tree before reaping the child.
	draining:
		for _, done := range [...]<-chan struct{}{outDone, errDone} {
			select {
			case <-done:
			case <-runCtx.Done():
				break draining
			}
		}
		if runCtx.Err() != nil {
			tree.terminate(cmd)
		} else if runtime.GOOS != "windows" {
			// Both pipes have drained. A later group signal could target a
			// reused PGID after Wait, so cancel only the direct child.
			tree.terminated = true
			stop := context.AfterFunc(runCtx, func() { _ = cmd.Process.Kill() })
			defer stop()
		}
	}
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
	// The hook is snapshotted before the call so production does not write
	// shared test state.
	postSelectHook := testPostSelectHook
	if !killed && runCtx.Err() != nil {
		killed = true
		tree.terminate(cmd)
		if postSelectHook != nil {
			postSelectHook()
		}
	}

	// Both drain goroutines share one 500ms budget from the start of cleanup.
	// The wait is only those goroutines and that deadline.
	finishCanceled := func() (int, error) {
		deadline := time.Now().Add(500 * time.Millisecond)
		tree.terminate(cmd)
		_ = outR.Close()
		_ = errR.Close()
		joinDrainGoroutines(deadline, outDone, errDone, tree.stdinFinished())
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

	// A done context wins over the exit code and over a stdin read error.
	// A non-zero exit is returned as-is while the context is still active.
	// A source read error is returned only after a clean exit. A broken
	// write to the child stdin is ignored. Plain EOF never arrives here.
	waitStdin := func() (int, error, bool) {
		select {
		case <-tree.stdinFinished():
		case <-runCtx.Done():
			code, err := finishCanceled()
			return code, err, true
		}
		if err := runCtx.Err(); err != nil {
			code, err := finishCanceled()
			return code, err, true
		}
		return 0, nil, false
	}
	if waitErr != nil {
		var exitErr *exec.ExitError
		if errors.As(waitErr, &exitErr) {
			if code, err, stop := waitStdin(); stop {
				return code, err
			}
			return exitErr.ExitCode(), nil
		}
		if err := runCtx.Err(); err != nil {
			return finishCanceled()
		}
		return -1, waitErr
	}
	if code, err, stop := waitStdin(); stop {
		return code, err
	}
	// Classifying the copy error can run a caller Is or As method, which may
	// cancel after waitStdin already saw a live context. Check again before
	// publishing either success or that error.
	stdinErr := tree.stdinCopyErr()
	if err := runCtx.Err(); err != nil {
		return finishCanceled()
	}
	if stdinErr != nil {
		return -1, stdinErr
	}
	return 0, nil
}

// stdinIdle is closed. Platforms without a stdin copy report it as finished.
var stdinIdle = func() <-chan struct{} {
	ch := make(chan struct{})
	close(ch)
	return ch
}()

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

// copyUntilCancel reads pipe until it ends. Bytes are written to dst only
// while ctx is still active. Once ctx is done, further reads are discarded
// and Write is not called.
func copyUntilCancel(ctx context.Context, pipe io.Reader, dst io.Writer) {
	buf := make([]byte, 32*1024)
	for {
		n, err := pipe.Read(buf)
		if n > 0 && dst != nil && ctx.Err() == nil {
			if _, werr := dst.Write(buf[:n]); werr != nil {
				dst = nil
			}
		}
		if err != nil {
			return
		}
	}
}

// joinDrainGoroutines waits for both drain goroutines until deadline.
// The select is only the goroutines and that deadline.
func joinDrainGoroutines(deadline time.Time, outDone, errDone, stdinDone <-chan struct{}) {
	timer := time.NewTimer(time.Until(deadline))
	defer timer.Stop()
	for outDone != nil || errDone != nil || stdinDone != nil {
		select {
		case <-outDone:
			outDone = nil
		case <-errDone:
			errDone = nil
		case <-stdinDone:
			stdinDone = nil
		case <-timer.C:
			if !recvDone(outDone) || !recvDone(errDone) || !recvDone(stdinDone) {
				slog.Warn("pipe drain still active after child exit; detaching")
			}
			return
		}
	}
}

func recvDone(ch <-chan struct{}) bool {
	if ch == nil {
		return true
	}
	select {
	case <-ch:
		return true
	default:
		return false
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
