//go:build windows

package oscommands

import (
	"context"
	"errors"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"sync"
	"syscall"
	"unsafe"

	"golang.org/x/sys/windows"
)

const createNoWindow = 0x08000000

func init() {
	extensionJoin = filepath.Join
}

// procThreadAttributeJobList is PROC_THREAD_ATTRIBUTE_JOB_LIST. The attribute
// value is a pointer to the job handle the new process is created inside.
const procThreadAttributeJobList uintptr = 0x0002000D

func configureProcAttr(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{
		HideWindow:    true,
		CreationFlags: createNoWindow,
	}
}

func killProcessTree(cmd *exec.Cmd) {
	if cmd == nil || cmd.Process == nil {
		return
	}
	pid := strconv.Itoa(cmd.Process.Pid)
	tk := exec.Command("taskkill", "/PID", pid, "/T", "/F")
	tk.SysProcAttr = &syscall.SysProcAttr{
		HideWindow:    true,
		CreationFlags: createNoWindow,
	}
	if err := tk.Run(); err == nil {
		return
	}
	_ = cmd.Process.Kill()
}

// processJob owns the direct child because that child was created inside the
// job. The job is not marked kill-on-close: closing it on the success path
// must leave detached descendants running. Cancel terminates the job, which
// still reaches those descendants after the direct child has exited.
type processJob struct {
	handle     windows.Handle
	terminated bool
	stdin      *stdinCopy
}

// stdinCopy is the goroutine that feeds a non-file stdin. It starts only
// after CreateProcess has inherited the read end.
type stdinCopy struct {
	write *os.File
	once  sync.Once
	done  chan struct{}
	err   error
}

func (s *stdinCopy) closeWrite() {
	if s == nil {
		return
	}
	s.once.Do(func() {
		if s.write != nil {
			_ = s.write.Close()
		}
	})
}

func (s *stdinCopy) finished() <-chan struct{} {
	if s == nil || s.done == nil {
		return stdinIdle
	}
	return s.done
}

func startCommand(ctx context.Context, cmd *exec.Cmd) (processJob, error) {
	if cmd != nil && cmd.Err != nil {
		return processJob{}, cmd.Err
	}
	if err := ctx.Err(); err != nil {
		return processJob{}, err
	}
	job, err := windows.CreateJobObject(nil, nil)
	if err != nil {
		// No process is started. A jobless child would escape later taskkill.
		return processJob{}, err
	}
	pj := processJob{handle: job}
	if err := createProcessInJob(ctx, cmd, &pj); err != nil {
		_ = windows.CloseHandle(job)
		return processJob{}, err
	}
	return pj, nil
}

func (j *processJob) close() {
	if j == nil || j.handle == 0 {
		return
	}
	_ = windows.CloseHandle(j.handle)
	j.handle = 0
}

func (j *processJob) terminate(cmd *exec.Cmd) {
	if j == nil || j.terminated {
		return
	}
	j.terminated = true
	if j.handle != 0 {
		_ = windows.TerminateJobObject(j.handle, 1)
	} else {
		killProcessTree(cmd)
	}
	// Closing a full stdin pipe blocks while the child is still alive.
	if j.stdin != nil {
		j.stdin.closeWrite()
	}
}

func (j *processJob) stdinFinished() <-chan struct{} {
	if j == nil {
		return stdinIdle
	}
	return j.stdin.finished()
}

func (j *processJob) stdinCopyErr() error {
	if j == nil || j.stdin == nil {
		return nil
	}
	err := j.stdin.err
	if err == nil {
		return nil
	}
	// io.Copy already drops a plain EOF. A wrapped EOF is a source failure
	// and must not be ignored because errors.Is reports io.EOF. Only a
	// broken write to the child stdin is ignored.
	var tagged *childStdinWriteError
	if errors.As(err, &tagged) && brokenChildPipe(tagged.err) {
		return nil
	}
	return err
}

func brokenChildPipe(err error) bool {
	if err == nil {
		return false
	}
	if errors.Is(err, io.ErrClosedPipe) {
		return true
	}
	var pe *os.PathError
	if errors.As(err, &pe) {
		if errno, ok := pe.Err.(syscall.Errno); ok && (errno == windows.ERROR_BROKEN_PIPE || errno == windows.ERROR_NO_DATA) {
			return true
		}
	}
	return false
}

// childStdinWriteError marks a failure while writing to the child's stdin.
// A broken pipe from the caller's source reader is not wrapped.
type childStdinWriteError struct{ err error }

func (e *childStdinWriteError) Error() string { return e.err.Error() }

func (e *childStdinWriteError) Unwrap() error { return e.err }

type childStdinWriter struct{ f *os.File }

func (w childStdinWriter) Write(p []byte) (int, error) {
	n, err := w.f.Write(p)
	if err != nil {
		return n, &childStdinWriteError{err: err}
	}
	return n, nil
}

// createProcessInJob starts cmd inside job with CreateProcess. Descendants the
// child spawns are in the job from the first moment, including ones created
// before this function could assign the process. cmd.Process is set so Wait
// still works. Stdin, stdout, and stderr are the handles RunStream already owns.
func createProcessInJob(ctx context.Context, cmd *exec.Cmd, job *processJob) error {
	stdin, err := openStdin(cmd.Stdin)
	if err != nil {
		return err
	}
	defer stdin.cleanup()
	stdout, stdoutOwned, err := writerFile(cmd.Stdout)
	if err != nil {
		return err
	}
	defer func() {
		if stdoutOwned {
			_ = stdout.Close()
		}
	}()
	stderr, stderrOwned, err := writerFile(cmd.Stderr)
	if err != nil {
		return err
	}
	defer func() {
		if stderrOwned {
			_ = stderr.Close()
		}
	}()

	inH, outH, errH, closeDups, err := inheritableStd(stdin.file, stdout, stderr)
	if err != nil {
		return err
	}
	defer closeDups()

	exe, err := resolveExe(cmd)
	if err != nil {
		return err
	}
	exePtr, err := windows.UTF16PtrFromString(exe)
	if err != nil {
		return err
	}
	args := cmd.Args
	if len(args) == 0 {
		args = []string{exe}
	}
	cmdLine, err := windows.UTF16PtrFromString(windows.ComposeCommandLine(args))
	if err != nil {
		return err
	}
	var dirPtr *uint16
	if cmd.Dir != "" {
		dirPtr, err = windows.UTF16PtrFromString(cmd.Dir)
		if err != nil {
			return err
		}
	}
	envBlock, envPtr, err := environmentBlock(cmd.Env)
	if err != nil {
		return err
	}

	attr, err := windows.NewProcThreadAttributeList(2)
	if err != nil {
		return err
	}
	defer attr.Delete()
	jobs := []windows.Handle{job.handle}
	if err := attr.Update(procThreadAttributeJobList, unsafe.Pointer(&jobs[0]), unsafe.Sizeof(jobs[0])); err != nil {
		return err
	}
	inherited := []windows.Handle{inH, outH, errH}
	if err := attr.Update(
		windows.PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
		unsafe.Pointer(&inherited[0]),
		uintptr(len(inherited))*unsafe.Sizeof(inherited[0]),
	); err != nil {
		return err
	}

	si := &windows.StartupInfoEx{
		StartupInfo: windows.StartupInfo{
			Cb:        uint32(unsafe.Sizeof(windows.StartupInfoEx{})),
			Flags:     windows.STARTF_USESTDHANDLES,
			StdInput:  inH,
			StdOutput: outH,
			StdErr:    errH,
		},
		ProcThreadAttributeList: attr.List(),
	}
	flags := uint32(windows.CREATE_UNICODE_ENVIRONMENT | windows.EXTENDED_STARTUPINFO_PRESENT)
	if cmd.SysProcAttr != nil {
		flags |= cmd.SysProcAttr.CreationFlags
		if cmd.SysProcAttr.HideWindow {
			si.Flags |= windows.STARTF_USESHOWWINDOW
			si.ShowWindow = windows.SW_HIDE
		}
	}
	flags &^= windows.CREATE_BREAKAWAY_FROM_JOB
	flags &^= windows.CREATE_SUSPENDED

	if err := ctx.Err(); err != nil {
		return err
	}
	var pi windows.ProcessInformation
	err = windows.CreateProcess(exePtr, cmdLine, nil, nil, true, flags, envPtr, dirPtr, &si.StartupInfo, &pi)
	runtime.KeepAlive(jobs)
	runtime.KeepAlive(inherited)
	runtime.KeepAlive(envBlock)
	runtime.KeepAlive(stdin.file)
	runtime.KeepAlive(stdout)
	runtime.KeepAlive(stderr)
	if err != nil {
		return err
	}
	defer func() { _ = windows.CloseHandle(pi.Thread) }()
	defer func() { _ = windows.CloseHandle(pi.Process) }()
	proc, findErr := os.FindProcess(int(pi.ProcessId))
	if findErr != nil {
		_ = windows.TerminateJobObject(job.handle, 1)
		return findErr
	}
	cmd.Process = proc
	// CreateProcess has inherited the duplicate. The copy starts now, and
	// cleanup may close the parent's read end without closing the write end.
	job.stdin = stdin.startCopy()
	return nil
}

// resolveExe applies Windows PATHEXT to a nonempty Path. The string passed to
// CreateProcess keeps that path plus the extension that was found. Dir stays
// the child working directory. An empty Path is LookPath(Args[0]).
func resolveExe(cmd *exec.Cmd) (string, error) {
	if cmd == nil {
		return "", errors.New("nil command")
	}
	if cmd.Path == "" {
		name := ""
		if len(cmd.Args) > 0 {
			name = cmd.Args[0]
		}
		return exec.LookPath(name)
	}
	chosen, ok := resolveWindowsExe(cmd.Path, cmd.Dir, windowsPathExt(os.Getenv("PATHEXT")), windowsFullPath, windowsPathExists)
	if !ok {
		return "", errors.New("executable file not found: " + cmd.Path)
	}
	return chosen, nil
}

func windowsPathExists(path string) bool {
	info, err := os.Stat(path)
	return err == nil && !info.IsDir()
}

func windowsFullPath(name string) (string, error) {
	p, err := windows.UTF16PtrFromString(name)
	if err != nil {
		return "", err
	}
	n := uint32(100)
	for {
		buf := make([]uint16, n)
		n, err = windows.GetFullPathName(p, uint32(len(buf)), &buf[0], nil)
		if err != nil {
			return "", err
		}
		if n <= uint32(len(buf)) {
			return windows.UTF16ToString(buf[:n]), nil
		}
	}
}

func inheritableStd(stdin, stdout, stderr *os.File) (inH, outH, errH windows.Handle, cleanup func(), err error) {
	var dups []windows.Handle
	cleanup = func() {
		for _, h := range dups {
			_ = windows.CloseHandle(h)
		}
	}
	dup := func(f *os.File) (windows.Handle, error) {
		var h windows.Handle
		dupErr := windows.DuplicateHandle(
			windows.CurrentProcess(),
			windows.Handle(f.Fd()),
			windows.CurrentProcess(),
			&h,
			0,
			true,
			windows.DUPLICATE_SAME_ACCESS,
		)
		if dupErr != nil {
			return 0, dupErr
		}
		dups = append(dups, h)
		return h, nil
	}
	if inH, err = dup(stdin); err != nil {
		cleanup()
		return 0, 0, 0, nil, err
	}
	if outH, err = dup(stdout); err != nil {
		cleanup()
		return 0, 0, 0, nil, err
	}
	if errH, err = dup(stderr); err != nil {
		cleanup()
		return 0, 0, 0, nil, err
	}
	return inH, outH, errH, cleanup, nil
}

// stdinPipe is the parent's read end. write is set when the source is not an
// *os.File: the copy starts only after CreateProcess inherits its duplicate,
// so the read end is not closed early and the write end is not closed before
// the child has that handle.
type stdinPipe struct {
	file    *os.File
	write   *os.File
	reader  io.Reader
	owned   bool
	started bool
}

func (s *stdinPipe) cleanup() {
	if s == nil || s.file == nil {
		return
	}
	if s.owned {
		_ = s.file.Close()
	}
	if s.write != nil && !s.started {
		_ = s.write.Close()
	}
}

func (s *stdinPipe) startCopy() *stdinCopy {
	if s == nil || s.write == nil {
		return nil
	}
	s.started = true
	state := &stdinCopy{write: s.write, done: make(chan struct{})}
	reader := s.reader
	go func() {
		_, err := io.Copy(childStdinWriter{f: state.write}, reader)
		state.err = err
		state.closeWrite()
		close(state.done)
	}()
	return state
}

func openStdin(r io.Reader) (*stdinPipe, error) {
	if r == nil {
		f, err := os.Open(os.DevNull)
		if err != nil {
			return nil, err
		}
		return &stdinPipe{file: f, owned: true}, nil
	}
	if f, ok := r.(*os.File); ok {
		return &stdinPipe{file: f}, nil
	}
	pr, pw, err := os.Pipe()
	if err != nil {
		return nil, err
	}
	return &stdinPipe{file: pr, write: pw, reader: r, owned: true}, nil
}

func writerFile(w io.Writer) (*os.File, bool, error) {
	if w == nil {
		f, err := os.OpenFile(os.DevNull, os.O_WRONLY, 0)
		return f, true, err
	}
	f, ok := w.(*os.File)
	if !ok {
		return nil, false, errors.New("oscommands: windows job start requires an *os.File standard stream")
	}
	return f, false, nil
}

// environmentBlock returns a Windows environment block. A nil env is the
// parent environment after dedupe, SYSTEMROOT, and sort. A non-nil slice,
// including empty, is that slice and does not inherit. The pointer is never
// nil: an empty encoded block is two NULs.
func environmentBlock(env []string) (block []uint16, ptr *uint16, err error) {
	if env == nil {
		env = os.Environ()
	}
	prepared, prepErr := prepareWindowsEnv(env, os.Getenv("SYSTEMROOT"))
	if prepErr != nil {
		return nil, nil, prepErr
	}
	encoded, encErr := encodeWindowsEnvBlock(prepared)
	if encErr != nil {
		return nil, nil, encErr
	}
	return encoded, &encoded[0], nil
}
