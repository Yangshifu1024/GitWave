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

// WithReadLock acquires the global read semaphore and the repo's RLock.
// A canceled caller releases the semaphore immediately. The goroutine blocked
// in RLock only unlocks; it does not take the semaphore.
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

	rw := l.lockFor(key)
	acquired := make(chan struct{})
	go func() {
		rw.RLock()
		close(acquired)
	}()
	select {
	case <-acquired:
		if err := ctx.Err(); err != nil {
			rw.RUnlock()
			<-l.readSem
			return err
		}
		defer func() {
			rw.RUnlock()
			<-l.readSem
		}()
		return fn()
	case <-ctx.Done():
		<-l.readSem
		go func() {
			<-acquired
			rw.RUnlock()
		}()
		return ctx.Err()
	}
}

// WithWriteLock acquires an exclusive write lock for key.
// Waiting for the lock observes ctx. On cancel, a follow-up goroutine unlocks
// once Lock returns so the caller does not unlock as well.
func (l *RepoLocker) WithWriteLock(ctx context.Context, key string, fn func() error) error {
	if ctx == nil {
		ctx = context.Background()
	}
	if err := ctx.Err(); err != nil {
		return err
	}
	rw := l.lockFor(key)
	acquired := make(chan struct{})
	go func() {
		rw.Lock()
		close(acquired)
	}()
	select {
	case <-acquired:
		if err := ctx.Err(); err != nil {
			rw.Unlock()
			return err
		}
		defer rw.Unlock()
		return fn()
	case <-ctx.Done():
		go func() {
			<-acquired
			rw.Unlock()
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
