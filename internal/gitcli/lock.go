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
	locks   map[string]*sync.RWMutex
	readSem chan struct{}
}

// NewRepoLocker creates a RepoLocker with a global read concurrency limit of max(4, NumCPU).
func NewRepoLocker() *RepoLocker {
	limit := runtime.NumCPU()
	if limit < 4 {
		limit = 4
	}
	return &RepoLocker{
		locks:   make(map[string]*sync.RWMutex),
		readSem: make(chan struct{}, limit),
	}
}

func (l *RepoLocker) lockFor(key string) *sync.RWMutex {
	l.mu.Lock()
	defer l.mu.Unlock()
	rw, ok := l.locks[key]
	if !ok {
		rw = &sync.RWMutex{}
		l.locks[key] = rw
	}
	return rw
}

// WithReadLock acquires the global read semaphore and the repo's read lock.
// A nil ctx is treated as context.Background(). Waiting for the semaphore or
// the read lock stops when ctx ends; the callback runs only if ctx is still
// active after both are held. Cancellation does not stop fn once it has started.
func (l *RepoLocker) WithReadLock(ctx context.Context, key string, fn func() error) error {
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
	if err := waitLock(ctx, rw.RLock, rw.RUnlock); err != nil {
		return err
	}
	defer rw.RUnlock()
	if testAfterRepoLock != nil {
		testAfterRepoLock()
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
func (l *RepoLocker) WithWriteLock(ctx context.Context, key string, fn func() error) error {
	if ctx == nil {
		ctx = context.Background()
	}
	if err := ctx.Err(); err != nil {
		return err
	}

	rw := l.lockFor(key)
	if err := waitLock(ctx, rw.Lock, rw.Unlock); err != nil {
		return err
	}
	defer rw.Unlock()
	if testAfterRepoLock != nil {
		testAfterRepoLock()
	}
	if err := ctx.Err(); err != nil {
		return err
	}
	return fn()
}

// testBeforeRepoLock, when non-nil, runs in the lock helper immediately before
// Lock or RLock. It must not call back into RepoLocker. Production leaves it nil.
var testBeforeRepoLock func()

// testAfterRepoLock, when non-nil, runs on the caller after waitLock returns nil
// and the matching Unlock or RUnlock is deferred, before the ctx.Err check.
// Production leaves it nil.
var testAfterRepoLock func()

// waitLock calls lock on a helper goroutine so the wait can be interrupted.
// On success the caller owns the lock and must unlock it. If ctx ends first,
// a second goroutine waits until lock returns and then unlocks. The caller
// must not unlock on that path: sync.RWMutex panics on a double unlock.
func waitLock(ctx context.Context, lock, unlock func()) error {
	acquired := make(chan struct{})
	go func() {
		if testBeforeRepoLock != nil {
			testBeforeRepoLock()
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
		}()
		return ctx.Err()
	}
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
	return errors.As(err, &appErr) && appErr.Code == errcodes.GitIndexLocked
}

// RetryIndexLock retries fn up to 3 times (50ms -> 150ms -> 400ms) when it returns GitIndexLocked.
func RetryIndexLock(ctx context.Context, fn func() error) error {
	return retryIndexLockWithBackoffs(ctx, indexLockBackoffs, fn)
}

func retryIndexLockWithBackoffs(ctx context.Context, backoffs []time.Duration, fn func() error) error {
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
