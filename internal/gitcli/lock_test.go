package gitcli

import (
	"context"
	"errors"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

const lockTestTimeout = 2 * time.Second

// nilContext is the documented nil input. The nil value is not a nil literal
// at the call, so staticcheck SA1012 stays on production Context parameters.
func nilContext() context.Context {
	var ctx context.Context
	return ctx
}

func TestWithWriteLockCancelWhileWaiting(t *testing.T) {
	l := NewRepoLocker()
	const key = "write-cancel"
	release := holdWrite(t, l, key)
	defer release()

	started := armBeforeRepoLock(t, l)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	var called atomic.Bool
	errCh := startLock(t, func() error {
		return l.WithWriteLock(ctx, key, func() error {
			called.Store(true)
			return nil
		})
	})
	waitBeforeRepoLock(t, errCh, started)
	cancel()

	err := awaitLock(t, errCh, "cancelled WithWriteLock")
	if !errors.Is(err, context.Canceled) || err != context.Canceled { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatalf("error = %v, want context.Canceled", err)
	}
	if called.Load() {
		t.Fatal("fn called while write lock was still held")
	}

	release()
	later, laterCancel := context.WithTimeout(context.Background(), lockTestTimeout)
	defer laterCancel()
	if err := l.WithWriteLock(later, key, func() error { return nil }); err != nil {
		t.Fatalf("later WithWriteLock: %v", err)
	}
	if called.Load() {
		t.Fatal("abandoned waiter ran fn after the holder unlocked")
	}
}

func TestWithReadLockCancelWhileBlockedOnRLock(t *testing.T) {
	l := NewRepoLocker()
	const key = "read-cancel"
	release := holdWrite(t, l, key)
	defer release()

	started := armBeforeRepoLock(t, l)
	unlocked := armAfterCancelUnlock(t, l)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	var called atomic.Bool
	errCh := startLock(t, func() error {
		return l.WithReadLock(ctx, key, func() error {
			called.Store(true)
			return nil
		})
	})
	waitBeforeRepoLock(t, errCh, started)
	if len(l.readSem) != 1 {
		t.Fatalf("semaphore holders = %d, want 1", len(l.readSem))
	}
	cancel()

	err := awaitLock(t, errCh, "cancelled WithReadLock")
	if !errors.Is(err, context.Canceled) || err != context.Canceled { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatalf("error = %v, want context.Canceled", err)
	}
	if called.Load() {
		t.Fatal("fn called while writer held the lock")
	}
	if got := len(l.readSem); got != 0 {
		t.Fatalf("read semaphore leaked: %d", got)
	}

	// The cancelled reader must have returned its slot while the writer still
	// holds the mutex, so every semaphore slot can be taken again.
	limit := cap(l.readSem)
	letReadersGo := make(chan struct{})
	var closeReaders sync.Once
	releaseReaders := func() {
		closeReaders.Do(func() { close(letReadersGo) })
	}
	t.Cleanup(releaseReaders)
	var readers sync.WaitGroup
	readers.Add(limit)
	for range limit {
		go func() {
			defer readers.Done()
			_ = l.WithReadLock(context.Background(), key, func() error {
				<-letReadersGo
				return nil
			})
		}()
	}
	waitUntil(t, nil, "readers refilled semaphore", func() bool {
		return len(l.readSem) == limit
	})

	release()
	waitAfterCancelUnlock(t, unlocked)
	releaseReaders()
	waitGroup(t, &readers, "blocked readers")

	later, laterCancel := context.WithTimeout(context.Background(), lockTestTimeout)
	defer laterCancel()
	if err := l.WithWriteLock(later, key, func() error { return nil }); err != nil {
		t.Fatalf("later WithWriteLock: %v", err)
	}
	if called.Load() {
		t.Fatal("abandoned waiter ran fn after the writer unlocked")
	}
}

func TestRepoLockAlreadyDoneContext(t *testing.T) {
	cases := []struct {
		name string
		ctx  func(t *testing.T) context.Context
		want error
	}{
		{
			name: "canceled",
			ctx: func(t *testing.T) context.Context {
				t.Helper()
				ctx, cancel := context.WithCancel(context.Background())
				cancel()
				return ctx
			},
			want: context.Canceled,
		},
		{
			name: "deadline",
			ctx: func(t *testing.T) context.Context {
				t.Helper()
				ctx, cancel := context.WithDeadline(context.Background(), time.Now().Add(-time.Second))
				t.Cleanup(cancel)
				return ctx
			},
			want: context.DeadlineExceeded,
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			l := NewRepoLocker()
			const key = "already-done"
			release := holdWrite(t, l, key)
			defer release()

			var called atomic.Bool
			fn := func() error {
				called.Store(true)
				return nil
			}
			writeErr := callBeforeTimeout(t, "already done WithWriteLock", func() error {
				return l.WithWriteLock(tc.ctx(t), key, fn)
			})
			readErr := callBeforeTimeout(t, "already done WithReadLock", func() error {
				return l.WithReadLock(tc.ctx(t), key, fn)
			})
			for _, err := range []error{writeErr, readErr} {
				if !errors.Is(err, tc.want) || err != tc.want { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
					t.Fatalf("error = %v, want %v", err, tc.want)
				}
			}
			if called.Load() {
				t.Fatal("fn called")
			}
			if got := len(l.readSem); got != 0 {
				t.Fatalf("read semaphore leaked: %d", got)
			}
		})
	}
}

func TestRepoLockFnRunsWhenContextActive(t *testing.T) {
	l := NewRepoLocker()
	const key = "active"
	sentinel := errors.New("fn result")

	for range 2 {
		var ran bool
		err := l.WithWriteLock(context.Background(), key, func() error {
			ran = true
			return sentinel
		})
		if !ran || !errors.Is(err, sentinel) {
			t.Fatalf("write ran=%v err=%v", ran, err)
		}
		ran = false
		err = l.WithReadLock(context.Background(), key, func() error {
			ran = true
			return sentinel
		})
		if !ran || !errors.Is(err, sentinel) {
			t.Fatalf("read ran=%v err=%v", ran, err)
		}
	}

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	err := l.WithWriteLock(ctx, key, func() error {
		cancel()
		return sentinel
	})
	if !errors.Is(err, sentinel) {
		t.Fatalf("write fn error = %v, want sentinel", err)
	}
	ctx, cancel = context.WithCancel(context.Background())
	defer cancel()
	err = l.WithReadLock(ctx, key, func() error {
		cancel()
		return sentinel
	})
	if !errors.Is(err, sentinel) {
		t.Fatalf("read fn error = %v, want sentinel", err)
	}
}

func TestWithWriteLockNilContextWaits(t *testing.T) {
	l := NewRepoLocker()
	const key = "nil-write"
	release := holdWrite(t, l, key)
	defer release()

	started := armBeforeRepoLock(t, l)
	var called atomic.Bool
	errCh := startLock(t, func() error {
		return l.WithWriteLock(nilContext(), key, func() error {
			called.Store(true)
			return nil
		})
	})
	waitBeforeRepoLock(t, errCh, started)
	select {
	case err := <-errCh:
		t.Fatalf("nil context returned while lock held: %v", err)
	default:
	}

	release()
	if err := awaitLock(t, errCh, "nil context WithWriteLock"); err != nil {
		t.Fatal(err)
	}
	if !called.Load() {
		t.Fatal("fn not called")
	}
}

func TestWithReadLockNilContextWaits(t *testing.T) {
	l := NewRepoLocker()
	const key = "nil-read"
	release := holdWrite(t, l, key)
	defer release()

	var called atomic.Bool
	errCh := startLock(t, func() error {
		return l.WithReadLock(nilContext(), key, func() error {
			called.Store(true)
			return nil
		})
	})
	waitUntil(t, errCh, "nil context reader acquired semaphore", func() bool {
		return len(l.readSem) > 0
	})
	select {
	case err := <-errCh:
		t.Fatalf("nil context returned while writer held lock: %v", err)
	default:
	}

	release()
	if err := awaitLock(t, errCh, "nil context WithReadLock"); err != nil {
		t.Fatal(err)
	}
	if !called.Load() {
		t.Fatal("fn not called")
	}
}

func TestWithWriteLockDeadlineWhileWaiting(t *testing.T) {
	l := NewRepoLocker()
	const key = "write-deadline"
	release := holdWrite(t, l, key)
	defer release()

	started := armBeforeRepoLock(t, l)
	ctx, cancel := context.WithTimeout(context.Background(), 300*time.Millisecond)
	defer cancel()
	var called atomic.Bool
	errCh := startLock(t, func() error {
		return l.WithWriteLock(ctx, key, func() error {
			called.Store(true)
			return nil
		})
	})
	waitBeforeRepoLock(t, errCh, started)

	err := awaitLock(t, errCh, "deadline WithWriteLock")
	if !errors.Is(err, context.DeadlineExceeded) || err != context.DeadlineExceeded { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatalf("error = %v, want context.DeadlineExceeded", err)
	}
	if called.Load() {
		t.Fatal("fn called")
	}

	release()
	later, laterCancel := context.WithTimeout(context.Background(), lockTestTimeout)
	defer laterCancel()
	if err := l.WithWriteLock(later, key, func() error { return nil }); err != nil {
		t.Fatalf("later WithWriteLock: %v", err)
	}
}

func TestWithWriteLockCancelAfterAcquire(t *testing.T) {
	l := NewRepoLocker()
	const key = "write-after-acquire"
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	l.setAfterLockHook(func() { cancel() })
	t.Cleanup(func() { l.setAfterLockHook(nil) })

	called := false
	err := l.WithWriteLock(ctx, key, func() error {
		called = true
		return nil
	})
	if err != context.Canceled { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatalf("error = %v, want context.Canceled", err)
	}
	if called {
		t.Fatal("fn called")
	}

	later, laterCancel := context.WithTimeout(context.Background(), lockTestTimeout)
	defer laterCancel()
	if err := l.WithReadLock(later, key, func() error { return nil }); err != nil {
		t.Fatalf("later WithReadLock: %v", err)
	}
}

func TestWithReadLockCancelAfterAcquire(t *testing.T) {
	l := NewRepoLocker()
	const key = "read-after-acquire"
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	l.setAfterLockHook(func() { cancel() })
	t.Cleanup(func() { l.setAfterLockHook(nil) })

	called := false
	err := l.WithReadLock(ctx, key, func() error {
		called = true
		return nil
	})
	if err != context.Canceled { //nolint:errorlint // This assertion checks exact error identity or concrete representation.
		t.Fatalf("error = %v, want context.Canceled", err)
	}
	if called {
		t.Fatal("fn called")
	}

	later, laterCancel := context.WithTimeout(context.Background(), lockTestTimeout)
	defer laterCancel()
	if err := l.WithWriteLock(later, key, func() error { return nil }); err != nil {
		t.Fatalf("later WithWriteLock: %v", err)
	}
}

func holdWrite(t *testing.T, l *RepoLocker, key string) (release func()) {
	t.Helper()
	held := make(chan struct{})
	letGo := make(chan struct{})
	done := make(chan error, 1)
	go func() {
		done <- l.WithWriteLock(context.Background(), key, func() error {
			close(held)
			<-letGo
			return nil
		})
	}()
	select {
	case <-held:
	case err := <-done:
		t.Fatalf("holder exited early: %v", err)
	case <-time.After(lockTestTimeout):
		t.Fatal("timed out acquiring holder write lock")
	}

	var once sync.Once
	return func() {
		t.Helper()
		once.Do(func() {
			close(letGo)
			select {
			case err := <-done:
				if err != nil {
					t.Errorf("holder: %v", err)
				}
			case <-time.After(lockTestTimeout):
				t.Error("timed out waiting for holder to unlock")
			}
		})
	}
}

func startLock(t *testing.T, fn func() error) <-chan error {
	t.Helper()
	errCh := make(chan error, 1)
	go func() {
		errCh <- fn()
	}()
	return errCh
}

func awaitLock(t *testing.T, errCh <-chan error, what string) error {
	t.Helper()
	select {
	case err := <-errCh:
		return err
	case <-time.After(lockTestTimeout):
		t.Fatalf("timed out waiting for %s", what)
	}
	return nil
}

func callBeforeTimeout(t *testing.T, what string, fn func() error) error {
	t.Helper()
	return awaitLock(t, startLock(t, fn), what)
}

func waitUntil(t *testing.T, errCh <-chan error, what string, ready func() bool) {
	t.Helper()
	deadline := time.Now().Add(lockTestTimeout)
	for {
		if ready() {
			return
		}
		if errCh != nil {
			select {
			case err := <-errCh:
				t.Fatalf("%s: call returned early: %v", what, err)
			default:
			}
		}
		if time.Now().After(deadline) {
			t.Fatalf("timed out waiting until %s", what)
		}
		time.Sleep(time.Millisecond)
	}
}

func armBeforeRepoLock(t *testing.T, l *RepoLocker) <-chan struct{} {
	t.Helper()
	started := make(chan struct{})
	var once sync.Once
	l.setBeforeLockHook(func() {
		once.Do(func() { close(started) })
	})
	t.Cleanup(func() { l.setBeforeLockHook(nil) })
	return started
}

func armAfterCancelUnlock(t *testing.T, l *RepoLocker) <-chan struct{} {
	t.Helper()
	unlocked := make(chan struct{})
	var once sync.Once
	l.setAfterCancelUnlockHook(func() {
		once.Do(func() { close(unlocked) })
	})
	t.Cleanup(func() { l.setAfterCancelUnlockHook(nil) })
	return unlocked
}

func waitAfterCancelUnlock(t *testing.T, unlocked <-chan struct{}) {
	t.Helper()
	select {
	case <-unlocked:
	case <-time.After(lockTestTimeout):
		t.Fatal("timed out waiting for the abandoned read lock to unlock")
	}
}

func waitBeforeRepoLock(t *testing.T, errCh <-chan error, started <-chan struct{}) {
	t.Helper()
	select {
	case <-started:
	case err := <-errCh:
		t.Fatalf("lock call returned before Lock/RLock: %v", err)
	case <-time.After(lockTestTimeout):
		t.Fatal("timed out waiting for Lock/RLock")
	}
}

func waitGroup(t *testing.T, wg *sync.WaitGroup, what string) {
	t.Helper()
	done := make(chan struct{})
	go func() {
		wg.Wait()
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(lockTestTimeout):
		t.Fatalf("timed out waiting for %s", what)
	}
}

func TestRepoLockReleasesIdleKeys(t *testing.T) {
	l := NewRepoLocker()
	release := holdWrite(t, l, "shared")
	reader := armBeforeRepoLock(t, l)
	c, cancel := context.WithCancel(context.Background())
	errCh := startLock(t, func() error { return l.WithReadLock(c, "shared", func() error { return nil }) })
	waitBeforeRepoLock(t, errCh, reader)
	cancel()
	if err := awaitLock(t, errCh, "cancel"); !errors.Is(err, context.Canceled) {
		t.Fatal(err)
	}
	l.mu.Lock()
	refs := l.locks["shared"].refs
	l.mu.Unlock()
	if refs != 2 {
		t.Fatalf("holder + canceled waiter refs=%d", refs)
	}
	done := make(chan struct{})
	l.setAfterCancelUnlockHook(func() { close(done) })
	release()
	select {
	case <-done:
	case <-time.After(lockTestTimeout):
		t.Fatal("pending unlock")
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	if len(l.locks) != 0 {
		t.Fatalf("retained %d lock keys", len(l.locks))
	}
}
