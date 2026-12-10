//go:build darwin

package watcher

import (
	"os"
	"path/filepath"
	"slices"
	"sync"

	"github.com/fsnotify/fsnotify"
	"golang.org/x/sys/unix"
)

const kqNotes = unix.NOTE_DELETE | unix.NOTE_WRITE | unix.NOTE_RENAME | unix.NOTE_ATTRIB

type kqEntry struct {
	fd         int
	dev        int32
	ino        uint64
	dir        bool
	followLink bool
}

// kqWatch is a kqueue backend. Close stops the reader before it closes any
// descriptor the reader registered, so a late dir scan cannot leak an fd.
type kqWatch struct {
	mu         sync.Mutex
	closed     bool
	kq         int
	pipe       [2]int
	fds        map[string]kqEntry
	byFD       map[int]string
	seen       map[string]struct{}
	user       []string
	events     chan fsnotify.Event
	errors     chan error
	readerDone chan struct{}
}

func openBackend() (fsWatch, error) {
	kq, err := unix.Kqueue()
	if err != nil {
		return nil, err
	}
	unix.CloseOnExec(kq)
	var pipe [2]int
	if err := unix.Pipe(pipe[:]); err != nil {
		_ = unix.Close(kq)
		return nil, err
	}
	unix.CloseOnExec(pipe[0])
	unix.CloseOnExec(pipe[1])
	kev := unix.Kevent_t{}
	unix.SetKevent(&kev, pipe[0], unix.EVFILT_READ, unix.EV_ADD|unix.EV_ENABLE|unix.EV_ONESHOT)
	if n, err := unix.Kevent(kq, []unix.Kevent_t{kev}, nil, nil); n == -1 || err != nil {
		_ = unix.Close(pipe[0])
		_ = unix.Close(pipe[1])
		_ = unix.Close(kq)
		if err == nil {
			err = unix.EINVAL
		}
		return nil, err
	}
	w := &kqWatch{
		kq:         kq,
		pipe:       pipe,
		fds:        make(map[string]kqEntry),
		byFD:       make(map[int]string),
		seen:       make(map[string]struct{}),
		events:     make(chan fsnotify.Event, 256),
		errors:     make(chan error, 16),
		readerDone: make(chan struct{}),
	}
	go w.read()
	return w, nil
}

func (w *kqWatch) Events() <-chan fsnotify.Event { return w.events }
func (w *kqWatch) Errors() <-chan error          { return w.errors }

func (w *kqWatch) WatchList() []string {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return nil
	}
	out := make([]string, len(w.user))
	copy(out, w.user)
	return out
}

func (w *kqWatch) Add(name string) error {
	name = filepath.Clean(name)
	w.mu.Lock()
	_, err := w.watchOneLocked(name, true)
	if err != nil {
		w.mu.Unlock()
		return err
	}
	if !slices.Contains(w.user, name) {
		w.user = append(w.user, name)
	}
	dir := w.fds[name].dir
	w.mu.Unlock()
	if dir {
		w.scanChildren(name, false)
	}
	return nil
}

func (w *kqWatch) Remove(name string) error {
	name = filepath.Clean(name)
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return nil
	}
	w.unwatchLocked(name)
	prefix := name + string(filepath.Separator)
	var nested []string
	for path := range w.fds {
		if len(path) > len(prefix) && path[:len(prefix)] == prefix {
			nested = append(nested, path)
		}
	}
	for _, path := range nested {
		w.unwatchLocked(path)
	}
	filtered := w.user[:0]
	for _, path := range w.user {
		if path != name {
			filtered = append(filtered, path)
		}
	}
	w.user = filtered
	return nil
}

func (w *kqWatch) Close() error {
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return nil
	}
	w.closed = true
	w.mu.Unlock()

	// Wake the reader and wait until it can no longer register descriptors.
	_ = unix.Close(w.pipe[1])
	<-w.readerDone

	w.mu.Lock()
	fds := w.fds
	w.fds = nil
	w.byFD = nil
	w.mu.Unlock()
	for _, entry := range fds {
		_ = unix.Close(entry.fd)
	}
	_ = unix.Close(w.kq)
	_ = unix.Close(w.pipe[0])
	close(w.events)
	close(w.errors)
	return nil
}

// watchOneLocked replaces the descriptor when the path resolves to a different
// vnode. Explicit Add paths may follow a symlink, but child discovery only
// watches the symlink itself and never opens special files.
func (w *kqWatch) watchOneLocked(path string, followLink bool) (bool, error) {
	if w.closed {
		return false, fsnotify.ErrClosed
	}
	var info unix.Stat_t
	flags := unix.O_EVTONLY | unix.O_CLOEXEC
	var err error
	if followLink {
		err = unix.Stat(path, &info)
	} else {
		err = unix.Lstat(path, &info)
		flags |= unix.O_SYMLINK
	}
	if err != nil {
		return false, err
	}
	kind := info.Mode & unix.S_IFMT
	if kind != unix.S_IFREG && kind != unix.S_IFDIR && kind != unix.S_IFLNK {
		return false, unix.EINVAL
	}
	old, known := w.fds[path]
	if known && old.dev == info.Dev && old.ino == info.Ino {
		return false, nil
	}

	fd, err := unix.Open(path, flags, 0)
	if err != nil {
		return false, err
	}
	if err := unix.Fstat(fd, &info); err != nil {
		_ = unix.Close(fd)
		return false, err
	}
	kind = info.Mode & unix.S_IFMT
	if kind != unix.S_IFREG && kind != unix.S_IFDIR && kind != unix.S_IFLNK {
		_ = unix.Close(fd)
		return false, unix.EINVAL
	}
	if known && old.dev == info.Dev && old.ino == info.Ino {
		_ = unix.Close(fd)
		return false, nil
	}
	kev := unix.Kevent_t{}
	unix.SetKevent(&kev, fd, unix.EVFILT_VNODE, unix.EV_ADD|unix.EV_CLEAR|unix.EV_ENABLE)
	kev.Fflags = kqNotes
	if _, err := unix.Kevent(w.kq, []unix.Kevent_t{kev}, nil, nil); err != nil {
		_ = unix.Close(fd)
		return false, err
	}
	w.unwatchLocked(path)
	w.fds[path] = kqEntry{fd: fd, dev: info.Dev, ino: info.Ino, dir: kind == unix.S_IFDIR, followLink: followLink}
	w.byFD[fd] = path
	return true, nil
}

func (w *kqWatch) unwatchLocked(path string) {
	entry, ok := w.fds[path]
	if !ok {
		return
	}
	// Closing a vnode descriptor deletes its kqueue registration.
	delete(w.fds, path)
	delete(w.byFD, entry.fd)
	_ = unix.Close(entry.fd)
}

func (w *kqWatch) read() {
	defer close(w.readerDone)
	buf := make([]unix.Kevent_t, 64)
	for {
		n, err := unix.Kevent(w.kq, nil, buf, nil)
		if err != nil {
			if err == unix.EINTR {
				continue
			}
			w.mu.Lock()
			closed := w.closed
			w.mu.Unlock()
			if !closed && err != unix.EBADF {
				w.emitError(err)
			}
			return
		}
		w.mu.Lock()
		closed := w.closed
		w.mu.Unlock()
		if closed {
			return
		}
		for i := 0; i < n; i++ {
			ev := buf[i]
			if ev.Filter == unix.EVFILT_READ || int(ev.Ident) == w.pipe[0] {
				return
			}
			if ev.Flags&unix.EV_ERROR != 0 {
				continue
			}
			w.handleVnode(int(ev.Ident), ev.Fflags)
		}
	}
}

func (w *kqWatch) handleVnode(fd int, flags uint32) {
	w.mu.Lock()
	path := w.byFD[fd]
	entry, watching := w.fds[path]
	if w.closed || !watching {
		w.mu.Unlock()
		return
	}
	replaced := false
	if flags&(unix.NOTE_DELETE|unix.NOTE_RENAME) != 0 {
		var err error
		replaced, err = w.watchOneLocked(path, entry.followLink)
		if err != nil {
			w.unwatchLocked(path)
		}
		// The descriptor number of an old event may have been reused.
		// Keep the current registration if the path still has its vnode.
	}
	scan := w.fds[path].dir && (replaced || flags&unix.NOTE_WRITE != 0)
	w.mu.Unlock()
	if scan {
		w.scanChildren(path, true)
		flags &^= unix.NOTE_WRITE
	}
	if note := kqEvent(path, flags); note.Op != 0 {
		w.emit(note)
	}
}

func (w *kqWatch) scanChildren(dir string, notify bool) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	w.forgetMissingDirs(dir, entries)
	for _, entry := range entries {
		kind := entry.Type()
		if !kind.IsDir() && !kind.IsRegular() && kind&os.ModeSymlink == 0 {
			continue
		}
		path := filepath.Join(dir, entry.Name())
		w.mu.Lock()
		if w.closed || !w.fds[dir].dir {
			w.mu.Unlock()
			return
		}
		var changed bool
		if kind.IsDir() {
			_, seen := w.seen[path]
			changed = !seen
			w.seen[path] = struct{}{}
		} else {
			// Keep explicit registrations (such as a symlinked .git) following
			// their target when this non-recursive scan encounters them.
			changed, _ = w.watchOneLocked(path, w.fds[path].followLink)
		}
		w.mu.Unlock()
		if changed && notify {
			w.emit(fsnotify.Event{Name: path, Op: fsnotify.Create})
		}
	}
}

func (w *kqWatch) forgetMissingDirs(dir string, entries []os.DirEntry) {
	present := make(map[string]struct{}, len(entries))
	for _, entry := range entries {
		if entry.IsDir() {
			present[filepath.Join(dir, entry.Name())] = struct{}{}
		}
	}
	w.mu.Lock()
	defer w.mu.Unlock()
	for path := range w.seen {
		// filepath.Dir keeps a literal backslash inside one macOS file name.
		if filepath.Dir(path) != dir {
			continue
		}
		if _, ok := present[path]; ok {
			continue
		}
		delete(w.seen, path)
	}
}

func (w *kqWatch) emit(ev fsnotify.Event) {
	select {
	case w.events <- ev:
	default:
	}
}

func (w *kqWatch) emitError(err error) {
	if err == nil {
		return
	}
	select {
	case w.errors <- err:
	default:
	}
}

func kqEvent(path string, flags uint32) fsnotify.Event {
	var op fsnotify.Op
	if flags&unix.NOTE_DELETE != 0 {
		op |= fsnotify.Remove
	}
	if flags&unix.NOTE_RENAME != 0 {
		op |= fsnotify.Rename
	}
	if flags&unix.NOTE_WRITE != 0 {
		op |= fsnotify.Write
	}
	if flags&unix.NOTE_ATTRIB != 0 {
		op |= fsnotify.Chmod
	}
	if op&fsnotify.Write != 0 && op&fsnotify.Remove != 0 {
		op &^= fsnotify.Write
	}
	return fsnotify.Event{Name: path, Op: op}
}
