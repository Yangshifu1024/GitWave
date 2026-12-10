//go:build windows

package watcher

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/fsnotify/fsnotify"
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
	win.mu.Lock()
	win.beforeRead = func() {
		once.Do(func() {
			close(entered)
			<-release
		})
	}
	win.mu.Unlock()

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
		ready := len(win.dirs) == 1 && win.readCalls > 0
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

func TestWindowsReadOverflowContinuesOnlyForExistingDirectory(t *testing.T) {
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	w := backend.(*winWatch)
	dir := &winDir{dir: t.TempDir()}
	for _, overflow := range []error{windows.ERROR_NOTIFY_ENUM_DIR, nil} {
		if !w.handleRead(dir, 0, overflow) {
			t.Fatalf("stopped after recoverable completion: %v", overflow)
		}
		select {
		case err := <-w.Errors():
			if !errors.Is(err, fsnotify.ErrEventOverflow) {
				t.Fatalf("reported %v instead of overflow", err)
			}
		default:
			t.Fatal("no refresh signal after overflow")
		}
	}
	dir.dir = filepath.Join(dir.dir, "removed")
	if w.handleRead(dir, 0, nil) {
		t.Fatal("retried notification for a directory that no longer exists")
	}
}

func TestWindowsValidatesAndDeduplicatesDirectoryPaths(t *testing.T) {
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	dir := t.TempDir()
	file := filepath.Join(dir, "file")
	if err := os.WriteFile(file, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := backend.Add(file); err == nil {
		t.Fatal("accepted a file as a directory watch")
	}
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	alias := strings.ToUpper(dir)
	if err := backend.Add(alias); err != nil {
		t.Fatal(err)
	}
	if watched := backend.WatchList(); len(watched) != 1 || watched[0] != dir {
		t.Fatalf("watched paths = %v, want [%s]", watched, dir)
	}
	if err := backend.Remove(alias); err != nil {
		t.Fatal(err)
	}
	if watched := backend.WatchList(); len(watched) != 0 {
		t.Fatalf("case-insensitive remove left watches: %v", watched)
	}
}
