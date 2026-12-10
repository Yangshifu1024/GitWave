package watcher

import (
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/fsnotify/fsnotify"
)

const watcherLeakTimeout = time.Second

func TestOverlappingWatchClosesPreviousLoop(t *testing.T) {
	dir1 := t.TempDir()
	dir2 := t.TempDir()
	dir3 := t.TempDir()

	w := NewRepoWatcher(time.Hour)
	releaseCh := make(chan struct{})
	var releaseOnce sync.Once
	release := func() { releaseOnce.Do(func() { close(releaseCh) }) }
	var overlap sync.WaitGroup
	t.Cleanup(func() {
		release()
		finished := make(chan struct{})
		go func() {
			overlap.Wait()
			_ = w.Close()
			close(finished)
		}()
		select {
		case <-finished:
		case <-time.After(watcherLeakTimeout):
			t.Error("Close timed out: watcher goroutine leaked")
		}
	})

	if err := w.Watch(dir1, nil); err != nil {
		t.Fatalf("Watch: %v", err)
	}
	first := w.fw
	firstDone := w.loopDone
	if first == nil || firstDone == nil {
		t.Fatal("first Watch did not start a loop")
	}

	started := make(chan struct{}, 2)
	var openedMu sync.Mutex
	var opened []*fsnotify.Watcher
	w.newWatcher = func() (*fsnotify.Watcher, error) {
		started <- struct{}{}
		<-releaseCh
		fw, err := fsnotify.NewWatcher()
		if err != nil {
			return nil, err
		}
		openedMu.Lock()
		opened = append(opened, fw)
		openedMu.Unlock()
		return fw, nil
	}

	errCh := make(chan error, 2)
	for _, dir := range []string{dir2, dir3} {
		overlap.Add(1)
		go func(dir string) {
			defer overlap.Done()
			errCh <- w.Watch(dir, nil)
		}(dir)
	}
	for range 2 {
		select {
		case <-started:
		case <-time.After(watcherLeakTimeout):
			t.Fatal("timed out waiting for overlapping Watch calls")
		}
	}
	release()
	overlap.Wait()
	close(errCh)
	for err := range errCh {
		if err != nil {
			t.Fatalf("overlapping Watch: %v", err)
		}
	}

	select {
	case <-firstDone:
	case <-time.After(watcherLeakTimeout):
		t.Fatal("first watcher loop did not exit")
	}
	if first.WatchList() != nil {
		t.Fatal("first watcher was not closed")
	}

	deadline := time.Now().Add(watcherLeakTimeout)
	for time.Now().Before(deadline) && w.loops.Load() != 1 {
		time.Sleep(5 * time.Millisecond)
	}
	if got := w.loops.Load(); got != 1 {
		t.Fatalf("active loops = %d, want 1", got)
	}

	openedMu.Lock()
	defer openedMu.Unlock()
	if len(opened) != 2 {
		t.Fatalf("overlapping Watch opened %d watchers, want 2", len(opened))
	}
	open := 0
	for _, fw := range opened {
		if fw.WatchList() != nil {
			open++
		}
	}
	if open != 1 {
		t.Fatalf("open watchers after overlap = %d, want 1", open)
	}
	if w.fw == nil || w.fw.WatchList() == nil {
		t.Fatal("latest Watch did not leave a running watcher")
	}
}

func TestWatchReturnsFilesystemWatcherFailure(t *testing.T) {
	t.Run("returns constructor error", func(t *testing.T) {
		w := NewRepoWatcher(time.Hour)
		t.Cleanup(func() { closeWatcherWithin(t, w) })

		want := errors.New("fsnotify: create watcher failed")
		w.newWatcher = func() (*fsnotify.Watcher, error) {
			return nil, want
		}
		err := w.Watch(t.TempDir(), nil)
		if !errors.Is(err, want) {
			t.Fatalf("Watch error = %v, want %v", err, want)
		}
		if w.fw != nil || w.loops.Load() != 0 {
			t.Fatal("failed Watch installed a loop")
		}
	})

	t.Run("keeps the running watcher", func(t *testing.T) {
		dir := t.TempDir()
		w := NewRepoWatcher(time.Hour)
		t.Cleanup(func() { closeWatcherWithin(t, w) })

		if err := w.Watch(dir, nil); err != nil {
			t.Fatalf("Watch: %v", err)
		}
		running := w.fw
		want := errors.New("fsnotify: create watcher failed")
		w.newWatcher = func() (*fsnotify.Watcher, error) {
			return nil, want
		}
		err := w.Watch(t.TempDir(), nil)
		if !errors.Is(err, want) {
			t.Fatalf("Watch error = %v, want %v", err, want)
		}
		if w.fw != running {
			t.Fatal("failed Watch replaced the running watcher")
		}
		if running.WatchList() == nil {
			t.Fatal("failed Watch closed the running watcher")
		}
		if w.loops.Load() != 1 {
			t.Fatalf("active loops = %d, want 1", w.loops.Load())
		}
	})
}

func closeWatcherWithin(t *testing.T, w *RepoWatcher) {
	t.Helper()
	finished := make(chan struct{})
	go func() {
		_ = w.Close()
		close(finished)
	}()
	select {
	case <-finished:
	case <-time.After(watcherLeakTimeout):
		t.Errorf("Close timed out: watcher goroutine leaked")
	}
}
