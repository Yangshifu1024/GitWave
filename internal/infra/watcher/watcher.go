package watcher

import (
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/fsnotify/fsnotify"
)

const defaultDebounce = 300 * time.Millisecond

// RepoWatcher watches the active repository for external filesystem & Git ref changes,
// coalescing noisy bursts and suppressing events generated during GitWave's own write locks.
type RepoWatcher struct {
	debounce time.Duration

	mu         sync.Mutex
	fw         *fsnotify.Watcher
	stopCh     chan struct{}
	loopDone   chan struct{}
	loopReady  chan struct{}
	closed     bool
	watching   string
	generation atomic.Uint64
	// loops is the number of watcher goroutines that have not returned.
	loops atomic.Int32

	// newWatcher, when set, replaces fsnotify.NewWatcher. Tests use it to
	// overlap Watch calls and to return a filesystem-watcher failure.
	newWatcher func() (*fsnotify.Watcher, error)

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
	myGen := w.generation.Add(1)
	repoPath = filepath.Clean(repoPath)

	fw, err := w.openWatcher()
	if err != nil {
		if !w.retireInstalled(myGen) {
			return nil
		}
		return err
	}

	matcher := loadIgnoreMatcher(repoPath)
	targets, topDirs := collectWatchDirs(repoPath, matcher)
	if err := fw.Add(repoPath); err != nil {
		_ = fw.Close()
		if !w.retireInstalled(myGen) {
			return nil
		}
		return err
	}
	for _, target := range targets {
		if target == repoPath {
			continue
		}
		_ = fw.Add(target)
	}

	w.mu.Lock()
	if !w.ownsGeneration(myGen) {
		w.mu.Unlock()
		_ = fw.Close()
		return nil
	}

	prev := w.detachLocked()
	stopCh := make(chan struct{})
	done := make(chan struct{})
	ready := make(chan struct{})
	w.fw = fw
	w.stopCh = stopCh
	w.loopDone = done
	w.loopReady = ready
	w.watching = repoPath
	go w.loop(fw, repoPath, matcher, topDirs, stopCh, done, ready, onChange)
	w.mu.Unlock()

	releaseDetached(prev)
	return nil
}

// detachedWatch is a loop removed from the active slot.
// releaseDetached signals it, waits until it returns, then closes its watcher.
type detachedWatch struct {
	fw   *fsnotify.Watcher
	stop chan struct{}
	done chan struct{}
}

// releaseDetached joins one detached loop and only then closes its watcher.
// It must not run while w.mu is held: Close waits for backend replies that the
// loop may still be issuing from Add or Remove.
func releaseDetached(d detachedWatch) {
	if d.stop != nil {
		close(d.stop)
	}
	if d.done != nil {
		<-d.done
	}
	if d.fw != nil {
		_ = d.fw.Close()
	}
}

// retireInstalled stops the watcher still installed when gen is the latest call.
// A superseded call returns false and leaves the newer watcher running.
func (w *RepoWatcher) retireInstalled(gen uint64) bool {
	w.mu.Lock()
	if !w.ownsGeneration(gen) {
		w.mu.Unlock()
		return false
	}
	prev := w.detachLocked()
	w.mu.Unlock()
	releaseDetached(prev)
	return true
}

// openWatcher creates the filesystem watcher for this call.
func (w *RepoWatcher) openWatcher() (*fsnotify.Watcher, error) {
	if w.newWatcher != nil {
		return w.newWatcher()
	}
	return fsnotify.NewWatcher()
}

// ownsGeneration reports whether gen is still the newest Watch and Close has not run.
// Caller must hold w.mu.
func (w *RepoWatcher) ownsGeneration(gen uint64) bool {
	return !w.closed && w.generation.Load() == gen
}

// detachLocked clears the active watcher. Caller must hold w.mu.
// The caller signals stop, waits on done, and closes fw outside the lock.
func (w *RepoWatcher) detachLocked() detachedWatch {
	d := detachedWatch{fw: w.fw, stop: w.stopCh, done: w.loopDone}
	w.fw = nil
	w.stopCh = nil
	w.loopDone = nil
	w.loopReady = nil
	w.watching = ""
	return d
}

func (w *RepoWatcher) loop(
	fw *fsnotify.Watcher,
	repoPath string,
	matcher *ignoreMatcher,
	watchedTopDirs map[string]struct{},
	stopCh <-chan struct{},
	done chan struct{},
	ready chan struct{},
	onChange func(),
) {
	defer close(done)
	defer w.loops.Add(-1)
	w.loops.Add(1)
	gitDir := resolveGitDir(repoPath)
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
		case ev, ok := <-fw.Events:
			if !ok {
				return
			}
			if !isContentChangeOp(ev.Op) || w.isSuppressed() {
				continue
			}
			cleanName := filepath.Clean(ev.Name)
			if cleanName == repoPath || (gitDir != "" && cleanName == filepath.Clean(gitDir)) {
				continue
			}
			if ev.Op == fsnotify.Write {
				if info, err := os.Stat(cleanName); err == nil && info.IsDir() {
					continue
				}
			}
			if isLocalExcludeFile(gitDir, ev.Name) {
				matcher = loadIgnoreMatcher(repoPath)
				syncTopLevelWatchDirs(fw, repoPath, matcher, watchedTopDirs)
				continue
			}
			if isIgnoreConfigFile(repoPath, ev.Name) {
				matcher = loadIgnoreMatcher(repoPath)
				syncTopLevelWatchDirs(fw, repoPath, matcher, watchedTopDirs)
			} else if shouldIgnorePath(ev.Name) || shouldIgnoreByMatcher(repoPath, ev.Name, matcher) {
				continue
			}
			if timer == nil {
				timer = time.NewTimer(w.debounce)
				timerC = timer.C
			} else {
				if !timer.Stop() {
					select {
					case <-timer.C:
					default:
					}
				}
				timer.Reset(w.debounce)
			}
		case _, ok := <-fw.Errors:
			if !ok {
				return
			}
		case <-timerC:
			timer = nil
			timerC = nil
			if !w.isSuppressed() && onChange != nil {
				onChange()
			}
		}
	}
}

// Stop stops watching the current repository without permanently closing the watcher.
// It joins only the loop it detached, not a loop a later Watch may have started.
func (w *RepoWatcher) Stop() {
	w.mu.Lock()
	prev := w.detachLocked()
	w.mu.Unlock()
	releaseDetached(prev)
}

// Close permanently stops and cleans up the RepoWatcher.
func (w *RepoWatcher) Close() error {
	w.mu.Lock()
	w.closed = true
	w.mu.Unlock()
	w.Stop()
	return nil
}

func collectWatchDirs(repoPath string, matcher *ignoreMatcher) ([]string, map[string]struct{}) {
	var dirs []string
	topDirs := make(map[string]struct{})
	addIfDir := func(p string) {
		if info, err := os.Stat(p); err == nil && info.IsDir() {
			dirs = append(dirs, p)
		}
	}

	addIfDir(repoPath)
	dotGit := resolveGitDir(repoPath)
	if dotGit == "" {
		dotGit = filepath.Join(repoPath, ".git")
	}
	addIfDir(dotGit)
	addIfDir(filepath.Join(dotGit, "refs"))
	addIfDir(filepath.Join(dotGit, "refs", "heads"))
	addIfDir(filepath.Join(dotGit, "info"))

	// Watch top-level non-ignored subdirectories inside the worktree.
	entries, err := os.ReadDir(repoPath)
	if err == nil {
		for _, e := range entries {
			if !e.IsDir() || isNoisyDirName(e.Name()) {
				continue
			}
			if matcher != nil && matcher.Match(e.Name(), true) {
				continue
			}
			sub := filepath.Join(repoPath, e.Name())
			dirs = append(dirs, sub)
			topDirs[sub] = struct{}{}
		}
	}
	return dirs, topDirs
}

func syncTopLevelWatchDirs(fw *fsnotify.Watcher, repoPath string, matcher *ignoreMatcher, watched map[string]struct{}) {
	entries, err := os.ReadDir(repoPath)
	if err != nil {
		return
	}
	wanted := make(map[string]struct{})
	for _, e := range entries {
		if !e.IsDir() || isNoisyDirName(e.Name()) {
			continue
		}
		if matcher != nil && matcher.Match(e.Name(), true) {
			continue
		}
		sub := filepath.Join(repoPath, e.Name())
		wanted[sub] = struct{}{}
		if _, ok := watched[sub]; !ok {
			_ = fw.Add(sub)
			watched[sub] = struct{}{}
		}
	}
	for existing := range watched {
		if _, ok := wanted[existing]; !ok {
			_ = fw.Remove(existing)
			delete(watched, existing)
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
	isDir := false
	if info, statErr := os.Stat(absPath); statErr == nil {
		isDir = info.IsDir()
	}
	return matcher.Match(slashed, isDir)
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
