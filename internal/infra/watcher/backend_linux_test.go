//go:build linux

package watcher

import (
	"errors"
	"testing"
	"time"

	"golang.org/x/sys/unix"
)

func TestLinuxCloseWakesBlockedReader(t *testing.T) {
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	ino := backend.(*inoWatch)
	status, err := unix.FcntlInt(uintptr(ino.fd), unix.F_GETFL, 0)
	if err != nil {
		t.Fatal(err)
	}
	if status&unix.O_NONBLOCK == 0 {
		t.Fatal("inotify descriptor is blocking")
	}
	fdFlags, err := unix.FcntlInt(uintptr(ino.fd), unix.F_GETFD, 0)
	if err != nil {
		t.Fatal(err)
	}
	if fdFlags&unix.FD_CLOEXEC == 0 {
		t.Fatal("inotify descriptor is not close-on-exec")
	}
	dir := t.TempDir()
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	ino.mu.Lock()
	registered := len(ino.byWD)
	ino.mu.Unlock()
	if registered == 0 {
		t.Fatal("Add did not register an inotify watch")
	}

	select {
	case <-ino.waiting:
	case <-time.After(time.Second):
		t.Fatal("reader did not reach poll")
	}
	finished := make(chan struct{})
	go func() {
		_ = backend.Close()
		close(finished)
	}()
	select {
	case <-finished:
	case <-time.After(time.Second):
		t.Fatal("Close did not return while the reader was waiting")
	}
	if _, err := unix.FcntlInt(uintptr(ino.fd), unix.F_GETFL, 0); !errors.Is(err, unix.EBADF) {
		t.Fatalf("inotify descriptor still open: %v", err)
	}
	if _, err := unix.InotifyAddWatch(ino.fd, dir, unix.IN_CREATE); !errors.Is(err, unix.EBADF) {
		t.Fatalf("watch on the closed inotify instance was retained: %v", err)
	}
}
