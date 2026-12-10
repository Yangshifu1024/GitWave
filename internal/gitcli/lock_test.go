package gitcli

import (
	"context"
	"errors"
	"runtime"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestWithWriteLockCancelUnblocksWaiter(t *testing.T) {
	locker := NewRepoLocker()
	const key = "repo-write"

	entered := make(chan struct{})
	release := make(chan struct{})
	t.Cleanup(func() {
		select {
		case <-release:
		default:
			close(release)
		}
	})
	holderDone := make(chan error, 1)
	go func() {
		holderDone <- locker.WithWriteLock(context.Background(), key, func() error {
			close(entered)
			<-release
			return nil
		})
	}()
	select {
	case <-entered:
	case <-time.After(2 * time.Second):
		t.Fatal("holder did not acquire the write lock")
	}

	var fnCalled atomic.Bool
	waiterCtx, cancelWaiter := context.WithCancel(context.Background())
	defer cancelWaiter()
	waiterDone := make(chan error, 1)
	go func() {
		waiterDone <- locker.WithWriteLock(waiterCtx, key, func() error {
			fnCalled.Store(true)
			return nil
		})
	}()
	waitForStackCount(t, "(*RepoLocker).WithWriteLock", 2)

	cancelWaiter()
	select {
	case err := <-waiterDone:
		if !errors.Is(err, context.Canceled) {
			t.Fatalf("waiter err = %v, want context.Canceled", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("cancelled write waiter hung")
	}
	if fnCalled.Load() {
		t.Fatal("cancelled write waiter called fn")
	}

	close(release)
	select {
	case err := <-holderDone:
		if err != nil {
			t.Fatalf("holder: %v", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("holder did not finish")
	}

	laterDone := make(chan error, 1)
	go func() {
		laterDone <- locker.WithWriteLock(context.Background(), key, func() error { return nil })
	}()
	select {
	case err := <-laterDone:
		if err != nil {
			t.Fatalf("later write: %v", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("later write hung; cancelled waiter left the lock held")
	}
}

func TestWithReadLockCancelReleasesSemaphore(t *testing.T) {
	locker := NewRepoLocker()
	const key = "repo-read"

	entered := make(chan struct{})
	release := make(chan struct{})
	t.Cleanup(func() {
		select {
		case <-release:
		default:
			close(release)
		}
	})
	holderDone := make(chan error, 1)
	go func() {
		holderDone <- locker.WithWriteLock(context.Background(), key, func() error {
			close(entered)
			<-release
			return nil
		})
	}()
	select {
	case <-entered:
	case <-time.After(2 * time.Second):
		t.Fatal("writer did not acquire the lock")
	}

	var fnCalled atomic.Bool
	readerCtx, cancelReader := context.WithCancel(context.Background())
	defer cancelReader()
	readerDone := make(chan error, 1)
	go func() {
		readerDone <- locker.WithReadLock(readerCtx, key, func() error {
			fnCalled.Store(true)
			return nil
		})
	}()
	waitForStack(t, "(*RepoLocker).WithReadLock.func1")

	cancelReader()
	select {
	case err := <-readerDone:
		if !errors.Is(err, context.Canceled) {
			t.Fatalf("reader err = %v, want context.Canceled", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("cancelled read waiter hung")
	}
	if fnCalled.Load() {
		t.Fatal("cancelled read waiter called fn")
	}
	if got := len(locker.readSem); got != 0 {
		t.Fatalf("cancelled read still holds %d semaphore slots", got)
	}

	close(release)
	select {
	case err := <-holderDone:
		if err != nil {
			t.Fatalf("writer: %v", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("writer did not finish")
	}

	laterDone := make(chan error, 1)
	go func() {
		laterDone <- locker.WithReadLock(context.Background(), key, func() error { return nil })
	}()
	select {
	case err := <-laterDone:
		if err != nil {
			t.Fatalf("later read: %v", err)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("later read hung; cancelled waiter left the lock held")
	}
}

func TestRepoLockAlreadyCanceledSkipsFn(t *testing.T) {
	locker := NewRepoLocker()
	ctx, cancel := context.WithCancel(context.Background())
	cancel()

	var readCalled, writeCalled bool
	readErr := locker.WithReadLock(ctx, "k", func() error {
		readCalled = true
		return nil
	})
	writeErr := locker.WithWriteLock(ctx, "k", func() error {
		writeCalled = true
		return nil
	})
	if readCalled || writeCalled {
		t.Fatalf("canceled context called fn read=%v write=%v", readCalled, writeCalled)
	}
	if !errors.Is(readErr, context.Canceled) || !errors.Is(writeErr, context.Canceled) {
		t.Fatalf("read=%v write=%v, want context.Canceled", readErr, writeErr)
	}
}

func TestRepoLockActiveContextRunsFn(t *testing.T) {
	locker := NewRepoLocker()
	readCalled := false
	writeCalled := false
	nilCalled := false
	if err := locker.WithReadLock(context.Background(), "k", func() error {
		readCalled = true
		return nil
	}); err != nil {
		t.Fatalf("read: %v", err)
	}
	if err := locker.WithWriteLock(context.Background(), "k", func() error {
		writeCalled = true
		return nil
	}); err != nil {
		t.Fatalf("write: %v", err)
	}
	if err := locker.WithWriteLock(nil, "k", func() error {
		nilCalled = true
		return nil
	}); err != nil {
		t.Fatalf("nil context: %v", err)
	}
	if !readCalled || !writeCalled || !nilCalled {
		t.Fatalf("fn calls read=%v write=%v nil=%v", readCalled, writeCalled, nilCalled)
	}
}

func waitForStack(t *testing.T, marker string) {
	t.Helper()
	waitUntilLock(t, func() bool {
		return strings.Contains(goroutineStacks(), marker)
	}, marker)
}

func waitForStackCount(t *testing.T, marker string, want int) {
	t.Helper()
	waitUntilLock(t, func() bool {
		return strings.Count(goroutineStacks(), marker) >= want
	}, marker)
}

func waitUntilLock(t *testing.T, cond func() bool, what string) {
	t.Helper()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if cond() {
			return
		}
		time.Sleep(2 * time.Millisecond)
	}
	t.Fatalf("timed out waiting for %s", what)
}

func goroutineStacks() string {
	buf := make([]byte, 1<<20)
	n := runtime.Stack(buf, true)
	return string(buf[:n])
}
