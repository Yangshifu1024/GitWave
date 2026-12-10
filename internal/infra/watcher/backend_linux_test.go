//go:build linux

package watcher

import (
	"encoding/binary"
	"errors"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/fsnotify/fsnotify"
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

func TestLinuxHandlesQueueOverflowWithoutWatchDescriptor(t *testing.T) {
	w := &inoWatch{errors: make(chan error, 1)}
	buf := make([]byte, unix.SizeofInotifyEvent)
	binary.NativeEndian.PutUint32(buf[0:4], ^uint32(0)) // Wd = -1
	binary.NativeEndian.PutUint32(buf[4:8], unix.IN_Q_OVERFLOW)
	w.parse(buf)
	select {
	case err := <-w.Errors():
		if !errors.Is(err, fsnotify.ErrEventOverflow) {
			t.Fatalf("error = %v, want overflow", err)
		}
	default:
		t.Fatal("inotify overflow was lost")
	}
}

func TestLinuxDeduplicatesAndRemovesMovedWatch(t *testing.T) {
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	parent := t.TempDir()
	dir := filepath.Join(parent, "watched")
	if err := os.Mkdir(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	for range 2 {
		if err := backend.Add(dir); err != nil {
			t.Fatal(err)
		}
	}
	if got := backend.WatchList(); len(got) != 1 || got[0] != dir {
		t.Fatalf("WatchList() = %v, want [%s]", got, dir)
	}
	if err := os.Rename(dir, filepath.Join(parent, "moved")); err != nil {
		t.Fatal(err)
	}
	select {
	case ev := <-backend.Events():
		if ev.Name != dir || ev.Op&fsnotify.Rename == 0 {
			t.Fatalf("event = %+v, want watched directory rename", ev)
		}
	case <-time.After(watcherLeakTimeout):
		t.Fatal("missing IN_MOVE_SELF event")
	}
	if got := backend.WatchList(); len(got) != 0 {
		t.Fatalf("moved directory watch not retired: %v", got)
	}
}
