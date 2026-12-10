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

// ErrIncompleteStdoutDrain is returned when FailIncompleteStdoutDrain is set
// and stdout is still copying after DrainJoinGrace. The pipe is closed first.
var ErrIncompleteStdoutDrain = errors.New("stdout drain did not finish before grace period")

// CmdSpec describes an external process invocation.
type CmdSpec struct {
	Dir           string
	Program       string
	Args          []string
	Env           []string
	Stdin         io.Reader
	Timeout       time.Duration
	LogRedactions []string
	// FailIncompleteStdoutDrain turns the post-exit stdout grace timeout into
	// an error. Leave it false to keep detaching and reporting success.
	FailIncompleteStdoutDrain bool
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
		killProcessTree(cmd)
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

	stdoutDrained := joinDrainTimeout(outDone, outR, DrainJoinGrace)
	_ = joinDrainTimeout(errDone, errR, DrainJoinGrace)

	if waitErr != nil {
		var exitErr *exec.ExitError
		if errors.As(waitErr, &exitErr) {
			return exitErr.ExitCode(), nil
		}
		return -1, waitErr
	}
	if spec.FailIncompleteStdoutDrain && !stdoutDrained {
		return -1, ErrIncompleteStdoutDrain
	}
	return 0, nil
}

func joinDrainTimeout(done <-chan struct{}, pipe io.Closer, grace time.Duration) bool {
	timer := time.NewTimer(grace)
	defer timer.Stop()
	select {
	case <-done:
		return true
	case <-timer.C:
		slog.Warn("pipe drain still active after child exit; detaching")
		_ = pipe.Close()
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
