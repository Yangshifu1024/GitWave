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
	deadline := time.Now().Add(time.Second)
	for {
		win.mu.Lock()
		closed := win.closed
		win.mu.Unlock()
		if closed {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("Close did not mark the backend closed")
		}
		time.Sleep(time.Millisecond)
	}
	close(release)
	select {
	case <-finished:
	case <-time.After(time.Second):
		t.Fatal("Close did not return after the reader observed closed")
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
	defer func() {
		finished := make(chan struct{})
		go func() {
			_ = backend.Close()
			close(finished)
		}()
		select {
		case <-finished:
		case <-time.After(time.Second):
			t.Error("Close blocked after Remove")
		}
	}()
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

	pending := time.Now().Add(time.Second)
	for {
		win.mu.Lock()
		ready := len(win.dirs) == 1 && win.dirs[0].submitted
		win.mu.Unlock()
		if ready {
			break
		}
		if time.Now().After(pending) {
			t.Fatal("read was not pending before Remove")
		}
		time.Sleep(time.Millisecond)
	}
	removed := make(chan error, 1)
	go func() {
		removed <- backend.Remove(dir)
	}()
	var removeErr error
	select {
	case removeErr = <-removed:
	case <-time.After(time.Second):
		t.Fatal("Remove blocked while a read was pending")
	}
	if removeErr != nil {
		t.Fatal(removeErr)
	}
	if _, err := windows.GetFileType(handle); err == nil {
		t.Fatal("Remove left the directory handle open")
	}
}
