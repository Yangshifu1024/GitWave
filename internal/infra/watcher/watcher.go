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

	mu       sync.Mutex
	fw       *fsnotify.Watcher
	stopCh   chan struct{}
	wg       sync.WaitGroup
	closed   bool
	watching string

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
func (w *RepoWatcher) Watch(repoPath string, onChange func()) error {
	w.Stop()

	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return nil
	}

	repoPath = filepath.Clean(repoPath)
	fw, err := fsnotify.NewWatcher()
	if err != nil {
		return err
	}

	matcher := loadIgnoreMatcher(repoPath)
	targets, topDirs := collectWatchDirs(repoPath, matcher)
	for _, target := range targets {
		_ = fw.Add(target)
	}

	stopCh := make(chan struct{})
	w.fw = fw
	w.stopCh = stopCh
	w.watching = repoPath
	w.wg.Add(1)

	go w.loop(fw, repoPath, matcher, topDirs, stopCh, onChange)
	return nil
}

func (w *RepoWatcher) loop(
	fw *fsnotify.Watcher,
	repoPath string,
	matcher *ignoreMatcher,
	watchedTopDirs map[string]struct{},
	stopCh <-chan struct{},
	onChange func(),
) {
	defer w.wg.Done()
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
func (w *RepoWatcher) Stop() {
	w.mu.Lock()
	fw := w.fw
	stopCh := w.stopCh
	w.fw = nil
	w.stopCh = nil
	w.watching = ""
	w.mu.Unlock()

	if stopCh != nil {
		close(stopCh)
	}
	if fw != nil {
		_ = fw.Close()
	}
	w.wg.Wait()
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
