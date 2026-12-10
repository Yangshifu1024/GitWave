//go:build darwin

package watcher

import (
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/fsnotify/fsnotify"
	"golang.org/x/sys/unix"
)

func TestDarwinFIFODoesNotBlockWatchOrClose(t *testing.T) {
	dir := t.TempDir()
	if err := unix.Mkfifo(filepath.Join(dir, "fifo"), 0o644); err != nil {
		t.Fatal(err)
	}
	w := NewRepoWatcher(time.Hour)
	watched := make(chan error, 1)
	go func() {
		watched <- w.Watch(dir, nil)
	}()
	select {
	case err := <-watched:
		if err != nil {
			t.Fatal(err)
		}
	case <-time.After(time.Second):
		t.Fatal("Watch blocked while opening a FIFO")
	}
	finished := make(chan struct{})
	go func() {
		_ = w.Close()
		close(finished)
	}()
	select {
	case <-finished:
	case <-time.After(time.Second):
		t.Fatal("Close blocked while a FIFO was open")
	}
}

func TestDarwinSubdirectoryCreateEmitsCreate(t *testing.T) {
	dir := t.TempDir()
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	sub := filepath.Join(dir, "child")
	if err := os.Mkdir(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	deadline := time.After(2 * time.Second)
	for {
		select {
		case ev := <-backend.Events():
			if ev.Op&fsnotify.Create != 0 && ev.Name == sub {
				kq := backend.(*kqWatch)
				kq.mu.Lock()
				defer kq.mu.Unlock()
				prefix := sub + string(filepath.Separator)
				for path := range kq.fds {
					if len(path) >= len(prefix) && path[:len(prefix)] == prefix {
						t.Fatalf("subdirectory child is watched: %s", path)
					}
				}
				return
			}
		case <-deadline:
			t.Fatal("creating a subdirectory did not emit a create notification")
		}
	}
}

func TestDarwinRecreatedDirectoryEmitsCreate(t *testing.T) {
	dir := t.TempDir()
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	if err := backend.Add(dir); err != nil {
		t.Fatal(err)
	}
	sub := filepath.Join(dir, "child")
	if err := os.Mkdir(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	if !waitCreate(backend, sub) {
		t.Fatal("first subdirectory create was not emitted")
	}
	if err := os.Remove(sub); err != nil {
		t.Fatal(err)
	}
	kq := backend.(*kqWatch)
	deadline := time.Now().Add(2 * time.Second)
	for {
		kq.mu.Lock()
		_, seen := kq.seen[sub]
		kq.mu.Unlock()
		if !seen {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("deleted subdirectory stayed in the seen cache")
		}
		time.Sleep(10 * time.Millisecond)
	}
	if err := os.Mkdir(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	if !waitCreate(backend, sub) {
		t.Fatal("recreating a subdirectory did not emit a create notification")
	}
}

func TestDarwinBackslashChildIsDroppedWhenMissing(t *testing.T) {
	dir := t.TempDir()
	w := &kqWatch{
		seen: make(map[string]struct{}),
	}
	path := filepath.Join(dir, `a\b`)
	w.seen[path] = struct{}{}
	w.forgetMissingDirs(dir, nil)
	if _, ok := w.seen[path]; ok {
		t.Fatal("missing direct child with a backslash stayed in the seen cache")
	}
}

func TestDarwinAtomicReplacementKeepsNewInodeWatched(t *testing.T) {
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	w := backend.(*kqWatch)
	dir := t.TempDir()
	target := filepath.Join(dir, "index")
	if err := os.WriteFile(target, []byte("old"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := w.Add(dir); err != nil {
		t.Fatal(err)
	}
	w.mu.Lock()
	old, ok := w.fds[target]
	w.mu.Unlock()
	if !ok {
		t.Fatal("initial file was not watched")
	}
	replacement := filepath.Join(t.TempDir(), "replacement")
	if err := os.WriteFile(replacement, []byte("new"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(replacement, target); err != nil {
		t.Fatal(err)
	}
	w.scanChildren(dir, false)
	w.handleVnode(old.fd, unix.NOTE_DELETE)
	var info unix.Stat_t
	if err := unix.Stat(target, &info); err != nil {
		t.Fatal(err)
	}
	w.mu.Lock()
	current, ok := w.fds[target]
	w.mu.Unlock()
	if !ok || current.ino == old.ino || current.ino != info.Ino || current.dev != info.Dev {
		t.Fatalf("replacement watch = %+v, old = %+v, inode = %d", current, old, info.Ino)
	}
	if err := os.WriteFile(target, []byte("updated in place"), 0o600); err != nil {
		t.Fatal(err)
	}
	deadline := time.After(2 * time.Second)
	for {
		select {
		case ev := <-w.Events():
			if ev.Name == target && ev.Op&fsnotify.Write != 0 {
				return
			}
		case <-deadline:
			t.Fatal("subsequent write to replacement inode was not observed")
		}
	}
}

func TestDarwinFollowsExplicitDirectoryLinkButNotChildLinks(t *testing.T) {
	dir := t.TempDir()
	rootLink := filepath.Join(t.TempDir(), "linked-root")
	if err := os.Symlink(dir, rootLink); err != nil {
		t.Fatal(err)
	}
	file := filepath.Join(dir, "file")
	if err := os.WriteFile(file, []byte("text"), 0o600); err != nil {
		t.Fatal(err)
	}
	outside := filepath.Join(t.TempDir(), "outside")
	if err := os.WriteFile(outside, []byte("external"), 0o600); err != nil {
		t.Fatal(err)
	}
	child := filepath.Join(rootLink, "child-link")
	if err := os.Symlink(outside, child); err != nil {
		t.Fatal(err)
	}
	backend, err := openBackend()
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = backend.Close() }()
	w := backend.(*kqWatch)
	if err := w.Add(rootLink); err != nil {
		t.Fatal(err)
	}
	w.mu.Lock()
	root := w.fds[rootLink]
	_, fileWatched := w.fds[filepath.Join(rootLink, "file")]
	link, linkWatched := w.fds[child]
	w.mu.Unlock()
	if !root.dir || !fileWatched {
		t.Fatal("symlinked directory did not watch its direct children")
	}
	var info unix.Stat_t
	if err := unix.Lstat(child, &info); err != nil {
		t.Fatal(err)
	}
	if !linkWatched || link.ino != info.Ino || link.dev != info.Dev {
		t.Fatal("child watcher did not open the symlink itself")
	}
}

func waitCreate(backend fsWatch, path string) bool {
	deadline := time.After(2 * time.Second)
	for {
		select {
		case ev := <-backend.Events():
			if ev.Op&fsnotify.Create != 0 && ev.Name == path {
				return true
			}
		case <-deadline:
			return false
		}
	}
}
