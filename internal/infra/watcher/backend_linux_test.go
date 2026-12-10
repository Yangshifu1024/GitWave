//go:build linux

package watcher

import (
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
}
