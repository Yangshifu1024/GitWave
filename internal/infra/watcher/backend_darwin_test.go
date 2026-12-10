//go:build darwin

package watcher

import (
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/fsnotify/fsnotify"
	"golang.org/x/sys/unix"
)

func TestDarwinFIFODoesNotBlockWatchOrClose(t *testing.T) {
	dir := t.TempDir()
	if err := unix.Mkfifo(filepath.Join(dir, "fifo"), 0o644); err != nil {
		t.Fatal(err)
	}
	w := NewRepoWatcher(time.Hour)
	watched := make(chan error, 1)
	go func() {
		watched <- w.Watch(dir, nil)
	}()
	select {
	case err := <-watched:
		if err != nil {
			t.Fatal(err)
		}
	case <-time.After(time.Second):
		t.Fatal("Watch blocked while opening a FIFO")
	}
	finished := make(chan struct{})
	go func() {
		_ = w.Close()
		close(finished)
	}()
	select {
	case <-finished:
	case <-time.After(time.Second):
		t.Fatal("Close blocked while a FIFO was open")
	}
}

func TestDarwinSubdirectoryCreateEmitsCreate(t *testing.T) {
	dir := t.TempDir()
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	sub := filepath.Join(dir, "child")
	if err := os.Mkdir(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	deadline := time.After(2 * time.Second)
	for {
		select {
		case ev := <-backend.Events():
			if ev.Op&fsnotify.Create != 0 && ev.Name == sub {
				kq := backend.(*kqWatch)
				kq.mu.Lock()
				defer kq.mu.Unlock()
				prefix := sub + string(filepath.Separator)
				for path := range kq.fds {
					if len(path) >= len(prefix) && path[:len(prefix)] == prefix {
						t.Fatalf("subdirectory child is watched: %s", path)
					}
				}
				return
			}
		case <-deadline:
			t.Fatal("creating a subdirectory did not emit a create notification")
		}
	}
}

func TestDarwinRecreatedDirectoryEmitsCreate(t *testing.T) {
	dir := t.TempDir()
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	sub := filepath.Join(dir, "child")
	if err := os.Mkdir(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	if !waitCreate(backend, sub) {
		t.Fatal("first subdirectory create was not emitted")
	}
	if err := os.Remove(sub); err != nil {
		t.Fatal(err)
	}
	kq := backend.(*kqWatch)
	deadline := time.Now().Add(2 * time.Second)
	for {
		kq.mu.Lock()
		_, seen := kq.seen[sub]
		kq.mu.Unlock()
		if !seen {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("deleted subdirectory stayed in the seen cache")
		}
		time.Sleep(10 * time.Millisecond)
	}
	if err := os.Mkdir(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	if !waitCreate(backend, sub) {
		t.Fatal("recreating a subdirectory did not emit a create notification")
	}
}

func TestDarwinBackslashChildIsDroppedWhenMissing(t *testing.T) {
	dir := t.TempDir()
	w := &kqWatch{
		seen: make(map[string]struct{}),
	}
	path := filepath.Join(dir, `a\b`)
	w.seen[path] = struct{}{}
	w.forgetMissingDirs(dir, nil)
	if _, ok := w.seen[path]; ok {
		t.Fatal("missing direct child with a backslash stayed in the seen cache")
	}
}

func waitCreate(backend fsWatch, path string) bool {
	deadline := time.After(2 * time.Second)
	for {
		select {
		case ev := <-backend.Events():
			if ev.Op&fsnotify.Create != 0 && ev.Name == path {
				return true
			}
		case <-deadline:
			return false
		}
	}
}
