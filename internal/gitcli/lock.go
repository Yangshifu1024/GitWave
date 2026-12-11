package gitcli

import (
	"context"
	"errors"
	"runtime"
	"strings"
	"sync"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

var indexLockBackoffs = []time.Duration{
	50 * time.Millisecond,
	150 * time.Millisecond,
	400 * time.Millisecond,
}

// RepoLocker serializes Git write operations per canonical common .git dir
// while allowing bounded concurrent read operations.
type RepoLocker struct {
	mu      sync.Mutex
	locks   map[string]*repoLock
	readSem chan struct{}

	// Test hooks stay nil in production. Loaders copy a hook out under mu and
	// the caller invokes that copy after releasing mu. A hook must not call
	// back into RepoLocker.
	beforeLockHook        func()
	afterLockHook         func()
	afterCancelUnlockHook func()
}

// refs counts both holders and waiters, including cancelled waiters until
// their background unlock completes.
type repoLock struct {
	sync.RWMutex
	refs int
}

// NewRepoLocker creates a RepoLocker with a global read concurrency limit of max(4, NumCPU).
func NewRepoLocker() *RepoLocker {
	limit := runtime.NumCPU()
	if limit < 4 {
		limit = 4
	}
	return &RepoLocker{
		locks:   make(map[string]*repoLock),
		readSem: make(chan struct{}, limit),
	}
}

func (l *RepoLocker) lockFor(key string) *repoLock {
	l.mu.Lock()
	defer l.mu.Unlock()
	rw, ok := l.locks[key]
	if !ok {
		rw = &repoLock{}
		l.locks[key] = rw
	}
	rw.refs++
	return rw
}

func (l *RepoLocker) release(key string, rw *repoLock) {
	l.mu.Lock()
	defer l.mu.Unlock()
	rw.refs--
	if rw.refs == 0 {
		delete(l.locks, key)
	}
}

// WithReadLock acquires the global read semaphore and the repo's read lock.
// A nil ctx is treated as context.Background(). Waiting for the semaphore or
// the read lock stops when ctx ends; the callback runs only if ctx is still
// active after both are held. Cancellation does not stop fn once it has started.
func (l *RepoLocker) WithReadLock(ctx context.Context, key string, fn func() error) error { //nolint:contextcheck // The public API accepts nil as a background context; non-nil callers retain cancellation.
	if ctx == nil {
		ctx = context.Background()
	}
	if err := ctx.Err(); err != nil {
		return err
	}

	select {
	case l.readSem <- struct{}{}:
	case <-ctx.Done():
		return ctx.Err()
	}
	defer func() { <-l.readSem }()

	rw := l.lockFor(key)
	unlock := func() {
		rw.RUnlock()
		l.release(key, rw)
	}
	if err := waitLock(ctx, l, rw.RLock, unlock); err != nil {
		return err
	}
	defer unlock()
	if hook := l.loadAfterLockHook(); hook != nil {
		hook()
	}
	if err := ctx.Err(); err != nil {
		return err
	}
	return fn()
}

// WithWriteLock acquires an exclusive write lock for key.
// A nil ctx is treated as context.Background(). Waiting stops when ctx ends;
// the callback runs only if ctx is still active after the lock is held.
// Cancellation does not stop fn once it has started.
func (l *RepoLocker) WithWriteLock(ctx context.Context, key string, fn func() error) error { //nolint:contextcheck // The public API accepts nil as a background context; non-nil callers retain cancellation.
	if ctx == nil {
		ctx = context.Background()
	}
	if err := ctx.Err(); err != nil {
		return err
	}

	rw := l.lockFor(key)
	unlock := func() {
		rw.Unlock()
		l.release(key, rw)
	}
	if err := waitLock(ctx, l, rw.Lock, unlock); err != nil {
		return err
	}
	defer unlock()
	if hook := l.loadAfterLockHook(); hook != nil {
		hook()
	}
	if err := ctx.Err(); err != nil {
		return err
	}
	return fn()
}

// waitLock calls lock on a helper goroutine so the wait can be interrupted.
// On success the caller owns the lock and must unlock it. If ctx ends first,
// a second goroutine waits until lock returns and then unlocks. The caller
// must not unlock on that path: sync.RWMutex panics on a double unlock.
func waitLock(ctx context.Context, l *RepoLocker, lock, unlock func()) error {
	acquired := make(chan struct{})
	go func() {
		if hook := l.loadBeforeLockHook(); hook != nil {
			hook()
		}
		lock()
		close(acquired)
	}()
	select {
	case <-acquired:
		return nil
	case <-ctx.Done():
		go func() {
			<-acquired
			unlock()
			if hook := l.loadAfterCancelUnlockHook(); hook != nil {
				hook()
			}
		}()
		return ctx.Err()
	}
}

func (l *RepoLocker) setBeforeLockHook(fn func()) {
	l.mu.Lock()
	l.beforeLockHook = fn
	l.mu.Unlock()
}

func (l *RepoLocker) setAfterLockHook(fn func()) {
	l.mu.Lock()
	l.afterLockHook = fn
	l.mu.Unlock()
}

func (l *RepoLocker) setAfterCancelUnlockHook(fn func()) {
	l.mu.Lock()
	l.afterCancelUnlockHook = fn
	l.mu.Unlock()
}

func (l *RepoLocker) loadBeforeLockHook() func() {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.beforeLockHook
}

func (l *RepoLocker) loadAfterLockHook() func() {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.afterLockHook
}

func (l *RepoLocker) loadAfterCancelUnlockHook() func() {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.afterCancelUnlockHook
}

// IsIndexLockError reports whether Git stderr indicates a contended .git/index.lock.
func IsIndexLockError(stderr string) bool {
	lower := strings.ToLower(stderr)
	return strings.Contains(lower, "index.lock") &&
		(strings.Contains(lower, "file exists") || strings.Contains(lower, "unable to create"))
}

// isErrIndexLocked checks whether err is an AppError with code GitIndexLocked.
func isErrIndexLocked(err error) bool {
	var appErr *domain.AppError
	if !errors.As(err, &appErr) || appErr == nil {
		return false
	}
	return appErr.Code == errcodes.GitIndexLocked
}

// RetryIndexLock retries fn up to 3 times (50ms -> 150ms -> 400ms) when it returns GitIndexLocked.
func RetryIndexLock(ctx context.Context, fn func() error) error {
	return retryIndexLockWithBackoffs(ctx, indexLockBackoffs, fn)
}

func retryIndexLockWithBackoffs(ctx context.Context, backoffs []time.Duration, fn func() error) error { //nolint:contextcheck // The public API accepts nil as a background context; non-nil callers retain cancellation.
	if ctx == nil {
		ctx = context.Background()
	}
	var err error
	for attempt := 0; attempt <= len(backoffs); attempt++ {
		err = fn()
		if err == nil || !isErrIndexLocked(err) {
			return err
		}
		if attempt == len(backoffs) {
			break
		}
		timer := time.NewTimer(backoffs[attempt])
		select {
		case <-ctx.Done():
			timer.Stop()
			return ClassifyContextError(ctx.Err())
		case <-timer.C:
		}
	}
	return domain.NewProtocolError(
		errcodes.GitIndexLocked,
		"another Git process is holding .git/index.lock",
	).WithCause(err)
}
