//go:build windows

package oscommands

import (
	"errors"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"syscall"
	"unsafe"

	"golang.org/x/sys/windows"
)

const createNoWindow = 0x08000000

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
	handle windows.Handle
}

func startCommand(cmd *exec.Cmd) (processJob, error) {
	if cmd != nil && cmd.Err != nil {
		return processJob{}, cmd.Err
	}
	job, err := windows.CreateJobObject(nil, nil)
	if err != nil {
		// Job creation failed. Start normally and let terminate fall back to taskkill.
		return processJob{}, cmd.Start()
	}
	if err := createProcessInJob(cmd, job); err != nil {
		_ = windows.CloseHandle(job)
		return processJob{}, err
	}
	return processJob{handle: job}, nil
}

func (j *processJob) close() {
	if j == nil || j.handle == 0 {
		return
	}
	_ = windows.CloseHandle(j.handle)
	j.handle = 0
}

func (j *processJob) terminate(cmd *exec.Cmd) {
	if j != nil && j.handle != 0 {
		_ = windows.TerminateJobObject(j.handle, 1)
		return
	}
	killProcessTree(cmd)
}

// createProcessInJob starts cmd inside job with CreateProcess. Descendants the
// child spawns are in the job from the first moment, including ones created
// before this function could assign the process. cmd.Process is set so Wait
// still works. Stdin, stdout, and stderr are the handles RunStream already owns.
func createProcessInJob(cmd *exec.Cmd, job windows.Handle) error {
	stdin, stdinOwned, err := readerFile(cmd.Stdin)
	if err != nil {
		return err
	}
	stdout, stdoutOwned, err := writerFile(cmd.Stdout)
	if err != nil {
		if stdinOwned {
			_ = stdin.Close()
		}
		return err
	}
	stderr, stderrOwned, err := writerFile(cmd.Stderr)
	if err != nil {
		if stdinOwned {
			_ = stdin.Close()
		}
		if stdoutOwned {
			_ = stdout.Close()
		}
		return err
	}
	defer func() {
		if stdinOwned {
			_ = stdin.Close()
		}
		if stdoutOwned {
			_ = stdout.Close()
		}
		if stderrOwned {
			_ = stderr.Close()
		}
	}()

	inH, outH, errH, closeDups, err := inheritableStd(stdin, stdout, stderr)
	if err != nil {
		return err
	}
	defer closeDups()

	exe := cmd.Path
	if cmd.Dir != "" && !filepath.IsAbs(exe) {
		exe = filepath.Join(cmd.Dir, exe)
	}
	exePtr, err := windows.UTF16PtrFromString(exe)
	if err != nil {
		return err
	}
	args := cmd.Args
	if len(args) == 0 {
		args = []string{cmd.Path}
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
	envBlock, err := utf16EnvBlock(cmd.Env)
	if err != nil {
		return err
	}
	var envPtr *uint16
	if len(envBlock) > 0 {
		envPtr = &envBlock[0]
	}

	attr, err := windows.NewProcThreadAttributeList(2)
	if err != nil {
		return err
	}
	defer attr.Delete()
	jobs := []windows.Handle{job}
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

	var pi windows.ProcessInformation
	err = windows.CreateProcess(exePtr, cmdLine, nil, nil, true, flags, envPtr, dirPtr, &si.StartupInfo, &pi)
	runtime.KeepAlive(jobs)
	runtime.KeepAlive(inherited)
	runtime.KeepAlive(envBlock)
	runtime.KeepAlive(stdin)
	runtime.KeepAlive(stdout)
	runtime.KeepAlive(stderr)
	if err != nil {
		return err
	}
	_ = windows.CloseHandle(pi.Thread)
	proc, findErr := os.FindProcess(int(pi.ProcessId))
	if findErr != nil {
		_ = windows.TerminateProcess(pi.Process, 1)
		_ = windows.CloseHandle(pi.Process)
		return findErr
	}
	_ = windows.CloseHandle(pi.Process)
	cmd.Process = proc
	return nil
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

func readerFile(r io.Reader) (*os.File, bool, error) {
	if r == nil {
		f, err := os.Open(os.DevNull)
		return f, true, err
	}
	if f, ok := r.(*os.File); ok {
		return f, false, nil
	}
	pr, pw, err := os.Pipe()
	if err != nil {
		return nil, false, err
	}
	go func() {
		_, _ = io.Copy(pw, r)
		_ = pw.Close()
	}()
	return pr, true, nil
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

func utf16EnvBlock(env []string) ([]uint16, error) {
	if len(env) == 0 {
		return nil, nil
	}
	var block []uint16
	for _, entry := range env {
		u, err := windows.UTF16FromString(entry)
		if err != nil {
			return nil, err
		}
		block = append(block, u...)
	}
	block = append(block, 0)
	return block, nil
}
