package oscommands

import (
	"bytes"
	"context"
	"errors"
	"io"
	"log/slog"
	"os/exec"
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

	outPipe, err := cmd.StdoutPipe()
	if err != nil {
		return -1, err
	}
	errPipe, err := cmd.StderrPipe()
	if err != nil {
		return -1, err
	}

	if err := cmd.Start(); err != nil {
		return -1, err
	}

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

	outDone := drain(outPipe, stdout)
	errDone := drain(errPipe, stderr)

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
		killProcessTree(cmd)
		waitErr = <-waitDone
	}

	if killed {
		// Force pipes closed on our side if a detached grandchild still holds them,
		// and wait briefly for drain goroutines to exit cleanly.
		_ = outPipe.Close()
		_ = errPipe.Close()
		joinDrainTimeout(outDone, outPipe, 500*time.Millisecond)
		joinDrainTimeout(errDone, errPipe, 500*time.Millisecond)
		return -1, runCtx.Err()
	}

	joinDrainTimeout(outDone, outPipe, DrainJoinGrace)
	joinDrainTimeout(errDone, errPipe, DrainJoinGrace)

	if waitErr != nil {
		var exitErr *exec.ExitError
		if errors.As(waitErr, &exitErr) {
			return exitErr.ExitCode(), nil
		}
		return -1, waitErr
	}
	return 0, nil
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
	prefix := key + "="
	for _, entry := range env {
		if len(entry) >= len(prefix) && entry[:len(prefix)] == prefix {
			found = entry[len(prefix):]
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
