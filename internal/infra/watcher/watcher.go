package watcher

import (
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"github.com/fsnotify/fsnotify"
)

const defaultDebounce = 300 * time.Millisecond

// worktreeWatchBudget caps optional nested worktree directory watches on
// non-recursive backends (inotify/kqueue). Beyond the budget, nested edits may
// only surface after a parent-directory refresh. Tests may lower this value.
var worktreeWatchBudget = 4096

// RepoWatcher watches the active repository for external filesystem & Git ref changes,
// coalescing noisy bursts and suppressing events generated during GitWave's own write locks.
type RepoWatcher struct {
	debounce time.Duration

	mu         sync.Mutex
	fw         fsWatch
	drain      *watcherDrain
	stopCh     chan struct{}
	loopDone   chan struct{}
	loopReady  chan struct{}
	closed     bool
	watching   string
	generation atomic.Uint64
	// cleanups counts Watch calls and detached teardowns still running.
	cleanups sync.WaitGroup
	// loops is the number of watcher goroutines that have not returned.
	loops atomic.Int32

	// newWatcher, when set, replaces openBackend. Tests use it to overlap
	// Watch calls and to return a filesystem-watcher failure.
	newWatcher func() (fsWatch, error)

	suppressCount   atomic.Int32
	suppressedUntil atomic.Int64
}

// NewRepoWatcher creates an idle RepoWatcher with debounce interval (default 300ms).
func NewRepoWatcher(debounce time.Duration) *RepoWatcher {
	if debounce <= 0 {
		debounce = defaultDebounce
	}
	return &RepoWatcher{debounce: debounce}
}

// Suppress executes fn while suppressing change notifications caused by GitWave's own writes.
func (w *RepoWatcher) Suppress(fn func()) {
	w.suppressCount.Add(1)
	defer func() {
		w.suppressedUntil.Store(time.Now().Add(100 * time.Millisecond).UnixNano())
		w.suppressCount.Add(-1)
	}()
	fn()
}

func (w *RepoWatcher) isSuppressed() bool {
	if w.suppressCount.Load() > 0 {
		return true
	}
	return time.Now().UnixNano() < w.suppressedUntil.Load()
}

// Watch switches watching to repoPath, invoking onChange after debounced relevant edits.
// Only the latest call leaves a loop. A replaced loop is signaled to stop and joined
// before its filesystem watcher is closed, and that close happens outside w.mu.
func (w *RepoWatcher) Watch(repoPath string, onChange func()) error {
	_, err := w.WatchWithGeneration(repoPath, onChange)
	return err
}

// WatchWithGeneration also returns the installed watch's ownership token.
// A superseded or closed watch returns zero.
func (w *RepoWatcher) WatchWithGeneration(repoPath string, onChange func()) (uint64, error) {
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return 0, nil
	}
	myGen := w.generation.Add(1)
	w.cleanups.Add(1)
	w.mu.Unlock()
	defer w.cleanups.Done()
	repoPath = filepath.Clean(repoPath)

	fw, err := w.openWatcher()
	if err != nil {
		if !w.retireInstalled(myGen) {
			return 0, nil
		}
		return 0, err
	}
	// Drain Events and Errors before any Add, so the calling goroutine is never
	// the only reader while the backend replies.
	drain := startWatcherDrain(fw)

	matcher := loadIgnoreMatcher(repoPath)
	targets, worktreeDirs := collectWatchDirs(repoPath, matcher)
	for _, target := range append([]string{repoPath}, targets...) {
		if err := addWatchTarget(fw, repoPath, target); err != nil {
			if _, optional := worktreeDirs[target]; optional {
				delete(worktreeDirs, target)
				logOptionalWatchSkip(repoPath, target, err)
				continue
			}
			if target != repoPath && errors.Is(err, os.ErrNotExist) {
				continue // a Git subdirectory disappeared since discovery
			}
			shutdownWatcher(fw, drain)
			if !w.retireInstalled(myGen) {
				return 0, nil
			}
			return 0, fmt.Errorf("watch %q: %w", target, err)
		}
	}

	w.mu.Lock()
	if !w.ownsGeneration(myGen) {
		w.mu.Unlock()
		shutdownWatcher(fw, drain)
		return 0, nil
	}

	prev := w.detachLocked()
	stopCh := make(chan struct{})
	done := make(chan struct{})
	ready := make(chan struct{})
	w.fw = fw
	w.drain = drain
	w.stopCh = stopCh
	w.loopDone = done
	w.loopReady = ready
	w.watching = repoPath
	go w.loop(fw, drain.events, drain.errs, repoPath, matcher, worktreeDirs, stopCh, done, ready, onChange)
	w.mu.Unlock()

	w.finishDetached(prev)
	return myGen, nil
}

// detachedWatch is a loop removed from the active slot.
type detachedWatch struct {
	fw      fsWatch
	drain   *watcherDrain
	stop    chan struct{}
	done    chan struct{}
	tracked bool
}

// finishDetached signals one detached loop, waits until it returns, then closes
// its watcher. The drain keeps reading Events and Errors through that Close.
// It must not run while w.mu is held.
func (w *RepoWatcher) finishDetached(d detachedWatch) {
	if d.stop != nil {
		close(d.stop)
	}
	if d.done != nil {
		<-d.done
	}
	shutdownWatcher(d.fw, d.drain)
	if d.tracked {
		w.cleanups.Done()
	}
}

// retireInstalled stops the watcher still installed when gen is the latest call.
// After the cleanup it checks again, so a newer Watch that installed during the
// wait is left in place and the stale error is dropped.
func (w *RepoWatcher) retireInstalled(gen uint64) bool {
	w.mu.Lock()
	if !w.ownsGeneration(gen) {
		w.mu.Unlock()
		return false
	}
	prev := w.detachLocked()
	w.mu.Unlock()
	w.finishDetached(prev)
	w.mu.Lock()
	owns := w.ownsGeneration(gen)
	w.mu.Unlock()
	return owns
}

// openWatcher creates the filesystem watcher for this call.
func (w *RepoWatcher) openWatcher() (fsWatch, error) {
	if w.newWatcher != nil {
		return w.newWatcher()
	}
	return openBackend()
}

// ownsGeneration reports whether gen is still the newest Watch and Close has not run.
// Caller must hold w.mu.
func (w *RepoWatcher) ownsGeneration(gen uint64) bool {
	return !w.closed && w.generation.Load() == gen
}

// detachLocked clears the active watcher. Caller must hold w.mu.
// The caller signals stop, waits on done, and closes fw outside the lock.
func (w *RepoWatcher) detachLocked() detachedWatch {
	d := detachedWatch{fw: w.fw, drain: w.drain, stop: w.stopCh, done: w.loopDone}
	if d.fw != nil || d.drain != nil || d.done != nil {
		w.cleanups.Add(1)
		d.tracked = true
	}
	w.fw = nil
	w.drain = nil
	w.stopCh = nil
	w.loopDone = nil
	w.loopReady = nil
	w.watching = ""
	return d
}

func (w *RepoWatcher) loop(
	fw fsWatch,
	events <-chan fsnotify.Event,
	errs <-chan error,
	repoPath string,
	matcher *ignoreMatcher,
	watchedDirs map[string]struct{},
	stopCh <-chan struct{},
	done chan struct{},
	ready chan struct{},
	onChange func(),
) {
	defer close(done)
	defer w.loops.Add(-1)
	w.loops.Add(1)
	gitDir := resolveGitDir(repoPath)
	notify := false
	rescan := false
	invalidated := map[string]bool{}
	var timer *time.Timer
	var timerC <-chan time.Time

	stopTimer := func() {
		if timer != nil {
			if !timer.Stop() {
				select {
				case <-timer.C:
				default:
				}
			}
			timer = nil
			timerC = nil
		}
	}
	defer stopTimer()

	// Closed immediately before select so a waiter observes the loop blocked there.
	close(ready)

	for {
		select {
		case <-stopCh:
			return
		case ev, ok := <-events:
			if !ok {
				return
			}
			if !isContentChangeOp(ev.Op) {
				continue
			}
			cleanName := filepath.Clean(ev.Name)
			_, wasDir := watchedDirs[cleanName]
			if ev.Op == fsnotify.Write && (wasDir || cleanName == repoPath || cleanName == gitDir) {
				continue
			}
			configChanged := isLocalExcludeFile(gitDir, cleanName) || isIgnoreConfigFile(repoPath, cleanName)
			if !configChanged && (shouldIgnorePath(cleanName) || shouldIgnoreByMatcher(repoPath, cleanName, matcher)) {
				continue
			}
			if wasDir && ev.Op&(fsnotify.Remove|fsnotify.Rename) != 0 {
				invalidated[cleanName] = true
				rescan = true
			}
			if !rescan && ev.Op&fsnotify.Create != 0 {
				info, err := os.Lstat(cleanName)
				rescan = err == nil && info.IsDir()
			}
			rescan = rescan || configChanged
			notify = notify || (!isLocalExcludeFile(gitDir, cleanName) && !w.isSuppressed())
		case err, ok := <-errs:
			if !ok {
				return
			}
			if !errors.Is(err, fsnotify.ErrEventOverflow) || w.isSuppressed() {
				continue
			}
			rescan = true
			notify = true
		case <-timerC:
			timer = nil
			timerC = nil
			if rescan {
				matcher = loadIgnoreMatcher(repoPath)
				syncWorktreeDirs(fw, repoPath, matcher, watchedDirs, invalidated)
				clear(invalidated)
				rescan = false
			}
			if notify && !w.isSuppressed() && onChange != nil {
				onChange()
			}
			notify = false
			continue
		}
		if timer == nil {
			timer = time.NewTimer(w.debounce)
			timerC = timer.C
		} else {
			timer.Reset(w.debounce)
		}
	}
}

// Stop stops watching the current repository without permanently closing the watcher.
// It joins only the loop it detached, not a loop a later Watch may have started.
func (w *RepoWatcher) Stop() {
	w.stop(0)
}

// StopIfGeneration retires an installation only while its token is current.
func (w *RepoWatcher) StopIfGeneration(gen uint64) {
	if gen != 0 {
		w.stop(gen)
	}
}

func (w *RepoWatcher) stop(gen uint64) {
	w.mu.Lock()
	if gen != 0 && !w.ownsGeneration(gen) {
		w.mu.Unlock()
		return
	}
	w.generation.Add(1)
	prev := w.detachLocked()
	w.mu.Unlock()
	w.finishDetached(prev)
}

// Close permanently stops and cleans up the RepoWatcher.
// It waits for the active and already detached watches without holding w.mu.
func (w *RepoWatcher) Close() error {
	w.mu.Lock()
	w.closed = true
	prev := w.detachLocked()
	w.mu.Unlock()
	w.finishDetached(prev)
	w.cleanups.Wait()
	return nil
}

// watcherDrain reads a filesystem watcher's event channels until Close returns.
// The loop is not the reader, so Add and Remove can finish while the backend
// thread is delivering events.
type watcherDrain struct {
	events chan fsnotify.Event
	errs   chan error
	drop   chan struct{}
	done   chan struct{}
	once   sync.Once
}

func startWatcherDrain(fw fsWatch) *watcherDrain {
	d := &watcherDrain{
		events: make(chan fsnotify.Event),
		errs:   make(chan error),
		drop:   make(chan struct{}),
		done:   make(chan struct{}),
	}
	go d.run(fw.Events(), fw.Errors())
	return d
}

func (d *watcherDrain) stopForward() {
	if d == nil {
		return
	}
	d.once.Do(func() { close(d.drop) })
}

func (d *watcherDrain) run(events <-chan fsnotify.Event, errs <-chan error) {
	defer close(d.done)
	defer close(d.events)
	defer close(d.errs)

	var evBuf []fsnotify.Event
	var errBuf []error
	drop := d.drop
	for {
		if events == nil && errs == nil {
			return
		}
		var evSend chan fsnotify.Event
		var errSend chan error
		var evHead fsnotify.Event
		var errHead error
		if drop != nil && len(evBuf) > 0 {
			evHead = evBuf[0]
			evSend = d.events
		}
		if drop != nil && len(errBuf) > 0 {
			errHead = errBuf[0]
			errSend = d.errs
		}
		select {
		case <-drop:
			drop = nil
			evBuf = nil
			errBuf = nil
		case ev, ok := <-events:
			if !ok {
				events = nil
				continue
			}
			// Drop when the queue is full so this receive never waits on the loop.
			if drop != nil {
				if len(evBuf) < drainQueueLimit {
					evBuf = append(evBuf, ev)
				} else if len(errBuf) == 0 {
					errBuf = append(errBuf, fsnotify.ErrEventOverflow)
				}
			}
		case err, ok := <-errs:
			if !ok {
				errs = nil
				continue
			}
			if drop != nil && len(errBuf) < drainQueueLimit {
				errBuf = append(errBuf, err)
			}
		case evSend <- evHead:
			evBuf = evBuf[1:]
		case errSend <- errHead:
			errBuf = errBuf[1:]
		}
	}
}

// shutdownWatcher tells the drain to stop forwarding, closes the watcher, and
// waits until the drain has observed that Close.
func shutdownWatcher(fw fsWatch, d *watcherDrain) {
	if d != nil {
		d.stopForward()
	}
	if fw != nil {
		_ = fw.Close()
	}
	if d != nil {
		<-d.done
	}
}

func collectWatchDirs(repoPath string, matcher *ignoreMatcher) ([]string, map[string]struct{}) {
	var dirs []string
	worktreeDirs := make(map[string]struct{})
	addIfDir := func(p string) {
		if info, err := os.Stat(p); err == nil && info.IsDir() {
			dirs = append(dirs, p)
		}
	}

	dotGit := resolveGitDir(repoPath)
	if dotGit == "" {
		dotGit = filepath.Join(repoPath, ".git")
	}
	addIfDir(dotGit)
	addIfDir(filepath.Join(dotGit, "refs"))
	addIfDir(filepath.Join(dotGit, "refs", "heads"))
	addIfDir(filepath.Join(dotGit, "info"))

	for _, dir := range selectWorktreeWatchDirs(repoPath, matcher.dirs) {
		dirs = append(dirs, dir)
		worktreeDirs[dir] = struct{}{}
	}
	return dirs, worktreeDirs
}

// selectWorktreeWatchDirs keeps shallow directories first so a truncated budget
// still leaves a watched ancestor for deeper unwatched trees.
func selectWorktreeWatchDirs(repoPath string, discovered []string) []string {
	budget := worktreeWatchBudget
	if budget < 0 {
		budget = 0
	}
	if len(discovered) == 0 || budget == 0 {
		if len(discovered) > 0 {
			slog.Warn("worktree watch budget reached; nested directories beyond the budget rely on ancestor refresh",
				"repo", repoPath,
				"budget", budget,
				"discovered", len(discovered),
			)
		}
		return nil
	}
	ranked := append([]string(nil), discovered...)
	sort.SliceStable(ranked, func(i, j int) bool {
		di, dj := watchDirDepth(repoPath, ranked[i]), watchDirDepth(repoPath, ranked[j])
		if di != dj {
			return di < dj
		}
		return ranked[i] < ranked[j]
	})
	if len(ranked) > budget {
		slog.Warn("worktree watch budget reached; nested directories beyond the budget rely on ancestor refresh",
			"repo", repoPath,
			"budget", budget,
			"discovered", len(discovered),
		)
		ranked = ranked[:budget]
	}
	return ranked
}

func watchDirDepth(repoPath, abs string) int {
	rel, err := filepath.Rel(repoPath, abs)
	if err != nil {
		return int(^uint(0) >> 1)
	}
	rel = filepath.ToSlash(rel)
	if rel == "." {
		return 0
	}
	return strings.Count(rel, "/") + 1
}

func logOptionalWatchSkip(repoPath, target string, err error) {
	attrs := []any{"repo", repoPath, "path", target, "error", err}
	if isWatchQuotaError(err) {
		slog.Warn("filesystem watch quota exhausted; nested directory watches degraded", attrs...)
		return
	}
	slog.Warn("optional nested directory watch skipped", attrs...)
}

func isWatchQuotaError(err error) bool {
	var errno syscall.Errno
	if errors.As(err, &errno) {
		switch errno {
		case syscall.ENOSPC, syscall.EMFILE, syscall.ENOMEM:
			return true
		}
	}
	msg := strings.ToLower(err.Error())
	return strings.Contains(msg, "no space left") ||
		strings.Contains(msg, "too many open files") ||
		(strings.Contains(msg, "inotify") && strings.Contains(msg, "limit"))
}

func addWatchTarget(fw fsWatch, repoPath, target string) error {
	if tree, ok := fw.(treeWatch); ok {
		if target == repoPath {
			return tree.AddTree(repoPath)
		}
		rel, err := filepath.Rel(repoPath, target)
		if err == nil && filepath.IsLocal(rel) {
			return nil
		}
	}
	// A linked worktree's Git directory may be outside the watched root.
	return fw.Add(target)
}

func syncWorktreeDirs(fw fsWatch, repoPath string, matcher *ignoreMatcher, watched map[string]struct{}, invalidated map[string]bool) {
	selected := selectWorktreeWatchDirs(repoPath, matcher.dirs)
	if _, ok := fw.(treeWatch); ok {
		clear(watched)
		for _, dir := range selected {
			watched[dir] = struct{}{}
		}
		return
	}
	wanted := make(map[string]struct{}, len(selected))
	for _, dir := range selected {
		wanted[dir] = struct{}{}
	}
	for existing := range watched {
		_, keep := wanted[existing]
		for dir := existing; keep && len(invalidated) > 0; dir = filepath.Dir(dir) {
			if invalidated[dir] {
				keep = false
				break
			}
			if dir == filepath.Dir(dir) {
				break
			}
		}
		if !keep {
			_ = fw.Remove(existing)
			delete(watched, existing)
		}
	}
	// Remove old names before adding new names for the same directory inode.
	for dir := range wanted {
		if _, exists := watched[dir]; !exists {
			if err := fw.Add(dir); err != nil {
				logOptionalWatchSkip(repoPath, dir, err)
				continue
			}
			watched[dir] = struct{}{}
		}
	}
}

func shouldIgnoreByMatcher(repoPath, absPath string, matcher *ignoreMatcher) bool {
	if matcher == nil {
		return false
	}
	rel, err := filepath.Rel(repoPath, absPath)
	if err != nil {
		return false
	}
	slashed := filepath.ToSlash(rel)
	if slashed == "." || strings.HasPrefix(slashed, "../") || slashed == ".." {
		return false
	}
	// A native recursive watch also receives events for subtrees we pruned.
	parts := strings.Split(slashed, "/")
	for _, seg := range parts[:len(parts)-1] {
		if seg != ".git" && isNoisyDirName(seg) {
			return true
		}
	}
	if matcher.Match(slashed, false) {
		return true
	}
	// A non-recursive backend can report a write to an ignored directory
	// when its children change. Check the file type only for directory-only rules.
	if matcher.Match(slashed, true) {
		info, err := os.Lstat(absPath)
		return err == nil && info.IsDir()
	}
	return false
}

func isNoisyDirName(name string) bool {
	switch name {
	case ".git", "node_modules", "target", "target-nsh", "vendor", ".next", "dist", "build", "__pycache__":
		return true
	default:
		return false
	}
}

// isContentChangeOp ignores metadata-only events (such as fsnotify.Chmod emitted on macOS
// when read-only git commands inspect .git/index or .gitignore).
func isContentChangeOp(op fsnotify.Op) bool {
	return op&(fsnotify.Write|fsnotify.Create|fsnotify.Remove|fsnotify.Rename) != 0
}

func shouldIgnorePath(p string) bool {
	slashed := strings.TrimSuffix(filepath.ToSlash(p), "/")
	for _, noisyDir := range []string{
		"/.git/objects",
		"/.git/logs",
		"/.git/info",
		"/.git/gk",
		"/node_modules",
		"/target",
		"/vendor",
	} {
		if strings.HasSuffix(slashed, noisyDir) || strings.Contains(slashed, noisyDir+"/") {
			return true
		}
	}
	for _, noisyFile := range []string{
		"/.git/FETCH_HEAD",
		"/.git/COMMIT_EDITMSG",
		"/.git/ORIG_HEAD",
		".git/index.lock",
	} {
		if strings.Contains(slashed, noisyFile) {
			return true
		}
	}
	base := filepath.Base(p)
	if base == ".DS_Store" {
		return true
	}
	for _, suffix := range []string{".lock", ".tmp", ".swp", ".swo", "~"} {
		if strings.HasSuffix(base, suffix) {
			return true
		}
	}
	return false
}
