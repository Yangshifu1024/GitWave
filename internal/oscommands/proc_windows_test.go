//go:build windows

package oscommands

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	"golang.org/x/sys/windows"
)

// stillActive is the Win32 STILL_ACTIVE exit code.
const stillActive = 259

func TestTerminateJobObjectKillsDescendantAfterChildExits(t *testing.T) {
	cmd, job, pidFile := startJobbedDescendant(t)
	defer job.close()
	if err := cmd.Wait(); err != nil {
		t.Fatalf("direct child: %v", err)
	}
	pid := readWindowsPID(t, pidFile)
	t.Cleanup(func() { taskkillPID(pid) })
	if !waitProcessState(pid, true, 3*time.Second) {
		t.Fatal("descendant was not alive after the direct child exited")
	}
	job.terminate(cmd)
	if !waitProcessState(pid, false, 3*time.Second) {
		t.Fatal("TerminateJobObject left the descendant running")
	}
}

func TestClosingJobDoesNotKillDescendant(t *testing.T) {
	cmd, job, pidFile := startJobbedDescendant(t)
	defer job.close()
	if err := cmd.Wait(); err != nil {
		t.Fatalf("direct child: %v", err)
	}
	pid := readWindowsPID(t, pidFile)
	t.Cleanup(func() { taskkillPID(pid) })
	if !waitProcessState(pid, true, 3*time.Second) {
		t.Fatal("descendant was not alive after the direct child exited")
	}
	job.close()
	time.Sleep(300 * time.Millisecond)
	if !processRunning(pid) {
		t.Fatal("closing the job killed the descendant; KILL_ON_JOB_CLOSE must stay unset")
	}
}

// startJobbedDescendant starts PowerShell, assigns it to a job before the
// script creates a grandchild, and returns that still-running child.
func startJobbedDescendant(t *testing.T) (*exec.Cmd, processJob, string) {
	t.Helper()
	dir := t.TempDir()
	pidFile := filepath.Join(dir, "pid")
	quoted := strings.ReplaceAll(pidFile, "'", "''")
	script := fmt.Sprintf(
		`Start-Sleep -Milliseconds 500; $p = Start-Process -FilePath "$env:SystemRoot\System32\ping.exe" -ArgumentList '-n','30','127.0.0.1' -WindowStyle Hidden -PassThru; $p.Id | Out-File -FilePath '%s' -Encoding ascii`,
		quoted,
	)
	cmd := exec.Command("powershell", "-NoProfile", "-Command", script)
	configureProcAttr(cmd)
	if err := cmd.Start(); err != nil {
		t.Fatalf("start: %v", err)
	}
	t.Cleanup(func() {
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
		}
	})
	job := assignProcessJob(cmd)
	if job.handle == 0 {
		t.Fatal("job was not assigned; create or assign failed")
	}
	return cmd, job, pidFile
}

func readWindowsPID(t *testing.T, path string) int {
	t.Helper()
	deadline := time.Now().Add(3 * time.Second)
	var data []byte
	var err error
	for {
		data, err = os.ReadFile(path)
		if err == nil && strings.TrimSpace(string(data)) != "" {
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("read pid: %v", err)
		}
		time.Sleep(20 * time.Millisecond)
	}
	pid, err := strconv.Atoi(strings.TrimSpace(string(data)))
	if err != nil || pid <= 0 {
		t.Fatalf("pid %q: %v", data, err)
	}
	return pid
}

func waitProcessState(pid int, running bool, limit time.Duration) bool {
	deadline := time.Now().Add(limit)
	for {
		if processRunning(pid) == running {
			return true
		}
		if time.Now().After(deadline) {
			return false
		}
		time.Sleep(20 * time.Millisecond)
	}
}

func processRunning(pid int) bool {
	handle, err := windows.OpenProcess(windows.PROCESS_QUERY_LIMITED_INFORMATION, false, uint32(pid))
	if err != nil {
		return false
	}
	defer func() { _ = windows.CloseHandle(handle) }()
	var code uint32
	if err := windows.GetExitCodeProcess(handle, &code); err != nil {
		return false
	}
	return code == stillActive
}

func taskkillPID(pid int) {
	if pid <= 0 {
		return
	}
	_ = exec.Command("taskkill", "/PID", strconv.Itoa(pid), "/F", "/T").Run()
}
