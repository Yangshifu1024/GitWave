package watcher

import (
	"errors"
	"path/filepath"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/fsnotify/fsnotify"
)

const watcherLeakTimeout = time.Second

func TestOverlappingWatchClosesPreviousLoop(t *testing.T) {
	previous := t.TempDir()
	earlierPath := t.TempDir()
	laterPath := t.TempDir()

	w := NewRepoWatcher(time.Hour)
	releaseEarlier := signalOnce()
	releaseLater := signalOnce()
	var earlierWait, laterWait sync.WaitGroup
	t.Cleanup(func() {
		releaseEarlier.release()
		releaseLater.release()
		finished := make(chan struct{})
		go func() {
			earlierWait.Wait()
			laterWait.Wait()
			_ = w.Close()
			close(finished)
		}()
		select {
		case <-finished:
		case <-time.After(watcherLeakTimeout):
			t.Error("Close timed out: watcher goroutine leaked")
		}
	})

	if err := w.Watch(previous, nil); err != nil {
		t.Fatalf("Watch: %v", err)
	}
	previousFw := w.fw
	previousDone := w.loopDone
	waitLoopEntered(t, w)

	var call atomic.Int32
	var openedMu sync.Mutex
	opened := make([]*fsnotify.Watcher, 2)
	earlierEntered := make(chan struct{})
	laterEntered := make(chan struct{})
	w.newWatcher = func() (*fsnotify.Watcher, error) {
		i := int(call.Add(1)) - 1
		switch i {
		case 0:
			close(earlierEntered)
			releaseEarlier.wait()
		case 1:
			close(laterEntered)
			releaseLater.wait()
		default:
			t.Errorf("unexpected filesystem watcher")
		}
		fw, err := fsnotify.NewWatcher()
		if err != nil {
			return nil, err
		}
		if i >= 0 && i < len(opened) {
			openedMu.Lock()
			opened[i] = fw
			openedMu.Unlock()
		}
		return fw, nil
	}

	earlierErr := make(chan error, 1)
	laterErr := make(chan error, 1)
	earlierWait.Add(1)
	go func() {
		defer earlierWait.Done()
		earlierErr <- w.Watch(earlierPath, nil)
	}()
	select {
	case <-earlierEntered:
	case <-time.After(watcherLeakTimeout):
		t.Fatal("earlier Watch did not reach its barrier")
	}
	laterWait.Add(1)
	go func() {
		defer laterWait.Done()
		laterErr <- w.Watch(laterPath, nil)
	}()
	select {
	case <-laterEntered:
	case <-time.After(watcherLeakTimeout):
		t.Fatal("later Watch did not reach its barrier")
	}

	releaseLater.release()
	if err := waitWatchResult(t, laterErr); err != nil {
		t.Fatalf("later Watch: %v", err)
	}
	select {
	case <-previousDone:
	case <-time.After(watcherLeakTimeout):
		t.Fatal("previous watcher loop did not exit")
	}
	if previousFw.WatchList() != nil {
		t.Fatal("previous watcher was not closed")
	}
	waitLoopEntered(t, w)
	if got := w.loops.Load(); got != 1 {
		t.Fatalf("active loops = %d, want 1", got)
	}
	if w.watching != laterPath {
		t.Fatalf("installed path = %q, want %q", w.watching, laterPath)
	}
	installed := w.fw

	releaseEarlier.release()
	if err := <-earlierErr; err != nil {
		t.Fatalf("earlier Watch: %v", err)
	}
	if w.fw != installed || w.watching != laterPath {
		t.Fatalf("earlier Watch replaced installed path %q", w.watching)
	}
	if got := w.loops.Load(); got != 1 {
		t.Fatalf("active loops after earlier Watch = %d, want 1", got)
	}

	openedMu.Lock()
	defer openedMu.Unlock()
	if opened[0] == nil || opened[0].WatchList() != nil {
		t.Fatal("earlier watcher was not closed")
	}
	if opened[1] == nil || opened[1] != installed || opened[1].WatchList() == nil {
		t.Fatal("later watcher is not the running installation")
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
		if w.fw != nil || w.loops.Load() != 0 || w.watching != "" {
			t.Fatal("failed Watch installed a loop")
		}
	})

	t.Run("owning setup failure retires the installed watcher", func(t *testing.T) {
		dir := t.TempDir()
		w := NewRepoWatcher(time.Hour)
		t.Cleanup(func() { closeWatcherWithin(t, w) })

		if err := w.Watch(dir, nil); err != nil {
			t.Fatalf("Watch: %v", err)
		}
		waitLoopEntered(t, w)
		if got := w.loops.Load(); got != 1 {
			t.Fatalf("active loops = %d, want 1", got)
		}
		if w.watching != dir {
			t.Fatalf("installed path = %q, want %q", w.watching, dir)
		}
		running := w.fw
		done := w.loopDone

		want := errors.New("fsnotify: create watcher failed")
		w.newWatcher = func() (*fsnotify.Watcher, error) {
			return nil, want
		}
		err := w.Watch(t.TempDir(), nil)
		if !errors.Is(err, want) {
			t.Fatalf("Watch error = %v, want %v", err, want)
		}
		select {
		case <-done:
		case <-time.After(watcherLeakTimeout):
			t.Fatal("original watcher loop did not exit")
		}
		if w.loops.Load() != 0 || w.fw != nil || w.watching != "" {
			t.Fatalf("failed setup left path %q with %d loops", w.watching, w.loops.Load())
		}
		if running.WatchList() != nil {
			t.Fatal("original watcher was not closed")
		}
	})

	t.Run("stale setup failure keeps the installed watcher", func(t *testing.T) {
		original := t.TempDir()
		newer := t.TempDir()
		w := NewRepoWatcher(time.Hour)
		releaseStale := signalOnce()
		releaseNewer := signalOnce()
		var staleWait, newerWait sync.WaitGroup
		t.Cleanup(func() {
			releaseStale.release()
			releaseNewer.release()
			finished := make(chan struct{})
			go func() {
				staleWait.Wait()
				newerWait.Wait()
				_ = w.Close()
				close(finished)
			}()
			select {
			case <-finished:
			case <-time.After(watcherLeakTimeout):
				t.Error("Close timed out: watcher goroutine leaked")
			}
		})

		if err := w.Watch(original, nil); err != nil {
			t.Fatalf("Watch: %v", err)
		}
		waitLoopEntered(t, w)

		var call atomic.Int32
		staleEntered := make(chan struct{})
		newerEntered := make(chan struct{})
		want := errors.New("fsnotify: create watcher failed")
		w.newWatcher = func() (*fsnotify.Watcher, error) {
			switch int(call.Add(1)) - 1 {
			case 0:
				close(staleEntered)
				releaseStale.wait()
				return nil, want
			case 1:
				close(newerEntered)
				releaseNewer.wait()
				return fsnotify.NewWatcher()
			default:
				t.Errorf("unexpected filesystem watcher")
				return nil, want
			}
		}

		staleErr := make(chan error, 1)
		newerErr := make(chan error, 1)
		staleWait.Add(1)
		go func() {
			defer staleWait.Done()
			staleErr <- w.Watch(t.TempDir(), nil)
		}()
		select {
		case <-staleEntered:
		case <-time.After(watcherLeakTimeout):
			t.Fatal("stale Watch did not reach its barrier")
		}
		newerWait.Add(1)
		go func() {
			defer newerWait.Done()
			newerErr <- w.Watch(newer, nil)
		}()
		select {
		case <-newerEntered:
		case <-time.After(watcherLeakTimeout):
			t.Fatal("newer Watch did not reach its barrier")
		}

		releaseNewer.release()
		if err := waitWatchResult(t, newerErr); err != nil {
			t.Fatalf("newer Watch: %v", err)
		}
		waitLoopEntered(t, w)
		if got := w.loops.Load(); got != 1 {
			t.Fatalf("active loops = %d, want 1", got)
		}
		if w.watching != newer {
			t.Fatalf("installed path = %q, want %q", w.watching, newer)
		}
		installed := w.fw

		releaseStale.release()
		if err := <-staleErr; err != nil {
			t.Fatalf("stale Watch error = %v, want nil", err)
		}
		if got := w.loops.Load(); got != 1 {
			t.Fatalf("active loops = %d, want 1", got)
		}
		if w.watching != newer || w.fw != installed {
			t.Fatalf("stale failure changed installed path to %q", w.watching)
		}
	})

	t.Run("root registration failure", func(t *testing.T) {
		dir := t.TempDir()
		w := NewRepoWatcher(time.Hour)
		t.Cleanup(func() { closeWatcherWithin(t, w) })

		if err := w.Watch(dir, nil); err != nil {
			t.Fatalf("Watch: %v", err)
		}
		waitLoopEntered(t, w)
		if w.watching != dir {
			t.Fatalf("installed path = %q, want %q", w.watching, dir)
		}
		running := w.fw
		done := w.loopDone

		var candidate *fsnotify.Watcher
		w.newWatcher = func() (*fsnotify.Watcher, error) {
			fw, err := fsnotify.NewWatcher()
			candidate = fw
			return fw, err
		}
		missing := filepath.Join(t.TempDir(), "missing")
		err := w.Watch(missing, nil)
		if err == nil {
			t.Fatal("expected root registration error")
		}
		select {
		case <-done:
		case <-time.After(watcherLeakTimeout):
			t.Fatal("original watcher loop did not exit")
		}
		if w.fw != nil || w.watching != "" || w.loops.Load() != 0 {
			t.Fatalf("root registration failure left path %q", w.watching)
		}
		if running.WatchList() != nil {
			t.Fatal("original watcher was not closed")
		}
		if candidate == nil || candidate.WatchList() != nil {
			t.Fatal("failed candidate watcher was left open")
		}
	})
}

func TestWatchAfterCloseLeavesNoLoop(t *testing.T) {
	w := NewRepoWatcher(time.Hour)
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	if err := w.Watch(t.TempDir(), nil); err != nil {
		t.Fatalf("Watch after Close: %v", err)
	}
	if w.loops.Load() != 0 || w.fw != nil || w.watching != "" {
		t.Fatal("Watch after Close left a loop behind")
	}
}

func waitWatchResult(t *testing.T, errCh <-chan error) error {
	t.Helper()
	select {
	case err := <-errCh:
		return err
	case <-time.After(watcherLeakTimeout):
		t.Fatal("Watch did not return")
	}
	return nil
}

func waitLoopEntered(t *testing.T, w *RepoWatcher) {
	t.Helper()
	ready := w.loopReady
	if ready == nil {
		t.Fatal("watcher loop was not installed")
	}
	select {
	case <-ready:
	case <-time.After(watcherLeakTimeout):
		t.Fatal("watcher loop did not enter select")
	}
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

type onceSignal struct {
	ch   chan struct{}
	once sync.Once
}

func signalOnce() *onceSignal {
	return &onceSignal{ch: make(chan struct{})}
}

func (s *onceSignal) wait() { <-s.ch }

func (s *onceSignal) release() {
	s.once.Do(func() { close(s.ch) })
}
