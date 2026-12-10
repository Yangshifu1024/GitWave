//go:build windows

package watcher

import (
	"sync"
	"testing"
	"time"

	"golang.org/x/sys/windows"
)

func TestWindowsCloseBeforeReadStarts(t *testing.T) {
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	win := backend.(*winWatch)
	entered := make(chan struct{})
	release := make(chan struct{})
	var once sync.Once
	win.beforeRead = func() {
		once.Do(func() {
			close(entered)
			<-release
		})
	}

	dir := t.TempDir()
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	select {
	case <-entered:
	case <-time.After(time.Second):
		t.Fatal("reader did not reach the pre-read hook")
	}

	finished := make(chan struct{})
	go func() {
		_ = backend.Close()
		close(finished)
	}()
	close(release)
	select {
	case <-finished:
	case <-time.After(time.Second):
		t.Fatal("Close did not return before the reader entered its read")
	}
	win.mu.Lock()
	reads := win.readCalls
	win.mu.Unlock()
	if reads != 0 {
		t.Fatalf("ReadDirectoryChanges calls = %d, want 0", reads)
	}
}

func TestWindowsRemoveClosesDirectoryHandle(t *testing.T) {
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	win := backend.(*winWatch)
	dir := t.TempDir()
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	win.mu.Lock()
	if len(win.dirs) != 1 {
		win.mu.Unlock()
		t.Fatalf("dirs = %d, want 1", len(win.dirs))
	}
	handle := win.dirs[0].h
	win.mu.Unlock()

	if err := backend.Remove(dir); err != nil {
		t.Fatal(err)
	}
	if _, err := windows.GetFileType(handle); err == nil {
		t.Fatal("Remove left the directory handle open")
	}
}
