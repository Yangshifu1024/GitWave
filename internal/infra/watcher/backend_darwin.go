//go:build darwin

package watcher

import (
	"os"
	"path/filepath"
	"sync"

	"github.com/fsnotify/fsnotify"
	"golang.org/x/sys/unix"
)

const (
	kqFileNotes = unix.NOTE_DELETE | unix.NOTE_WRITE | unix.NOTE_RENAME | unix.NOTE_ATTRIB
	kqDirNotes  = unix.NOTE_DELETE | unix.NOTE_WRITE | unix.NOTE_RENAME | unix.NOTE_ATTRIB
)

// kqWatch is a kqueue backend. Close stops the reader before it closes any
// descriptor the reader registered, so a late dir scan cannot leak an fd.
type kqWatch struct {
	mu         sync.Mutex
	closed     bool
	kq         int
	pipe       [2]int
	fds        map[string]int
	byFD       map[int]string
	dirs       map[string]struct{}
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
	var pipe [2]int
	if err := unix.Pipe(pipe[:]); err != nil {
		unix.Close(kq)
		return nil, err
	}
	unix.CloseOnExec(pipe[0])
	unix.CloseOnExec(pipe[1])
	kev := unix.Kevent_t{}
	unix.SetKevent(&kev, pipe[0], unix.EVFILT_READ, unix.EV_ADD|unix.EV_ENABLE|unix.EV_ONESHOT)
	if n, err := unix.Kevent(kq, []unix.Kevent_t{kev}, nil, nil); n == -1 || err != nil {
		unix.Close(pipe[0])
		unix.Close(pipe[1])
		unix.Close(kq)
		if err == nil {
			err = unix.EINVAL
		}
		return nil, err
	}
	w := &kqWatch{
		kq:         kq,
		pipe:       pipe,
		fds:        make(map[string]int),
		byFD:       make(map[int]string),
		dirs:       make(map[string]struct{}),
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
	fi, err := os.Lstat(name)
	if err != nil {
		return err
	}
	notes := uint32(kqFileNotes)
	if fi.IsDir() {
		notes = kqDirNotes
	}
	if err := w.watchOne(name, notes, fi.IsDir()); err != nil {
		return err
	}
	w.mu.Lock()
	if !w.closed {
		w.user = append(w.user, name)
	}
	w.mu.Unlock()
	if fi.IsDir() {
		w.watchChildren(name)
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
	for _, fd := range fds {
		_ = unix.Close(fd)
	}
	_ = unix.Close(w.kq)
	_ = unix.Close(w.pipe[0])
	close(w.events)
	close(w.errors)
	return nil
}

func (w *kqWatch) watchOne(path string, notes uint32, dir bool) error {
	path = filepath.Clean(path)
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return fsnotify.ErrClosed
	}
	if _, ok := w.fds[path]; ok {
		w.mu.Unlock()
		return nil
	}
	w.mu.Unlock()

	// O_NONBLOCK so a FIFO does not wait for a writer during Add or scanNew.
	fd, err := unix.Open(path, unix.O_RDONLY|unix.O_NONBLOCK|unix.O_CLOEXEC, 0)
	if err != nil {
		return err
	}
	kev := unix.Kevent_t{}
	unix.SetKevent(&kev, fd, unix.EVFILT_VNODE, unix.EV_ADD|unix.EV_CLEAR|unix.EV_ENABLE)
	kev.Fflags = notes
	if _, err := unix.Kevent(w.kq, []unix.Kevent_t{kev}, nil, nil); err != nil {
		_ = unix.Close(fd)
		return err
	}
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		_ = unix.Close(fd)
		return fsnotify.ErrClosed
	}
	if _, ok := w.fds[path]; ok {
		_ = unix.Close(fd)
		return nil
	}
	w.fds[path] = fd
	w.byFD[fd] = path
	if dir {
		w.dirs[path] = struct{}{}
	}
	return nil
}

func (w *kqWatch) watchChildren(dir string) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	for _, entry := range entries {
		path := filepath.Join(dir, entry.Name())
		if entry.IsDir() {
			w.mu.Lock()
			w.seen[path] = struct{}{}
			w.mu.Unlock()
			continue
		}
		if err := w.watchOne(path, kqFileNotes, false); err != nil {
			continue
		}
	}
}

func (w *kqWatch) unwatchLocked(path string) {
	fd, ok := w.fds[path]
	if !ok {
		return
	}
	kev := unix.Kevent_t{}
	unix.SetKevent(&kev, fd, unix.EVFILT_VNODE, unix.EV_DELETE)
	_, _ = unix.Kevent(w.kq, []unix.Kevent_t{kev}, nil, nil)
	delete(w.fds, path)
	delete(w.byFD, fd)
	delete(w.dirs, path)
	_ = unix.Close(fd)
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
			fd := int(ev.Ident)
			w.mu.Lock()
			path := w.byFD[fd]
			_, isDir := w.dirs[path]
			w.mu.Unlock()
			if path == "" {
				continue
			}
			flags := ev.Fflags
			if isDir && flags&unix.NOTE_WRITE != 0 {
				w.scanNew(path)
				flags &^= unix.NOTE_WRITE
			}
			if flags&(unix.NOTE_DELETE|unix.NOTE_RENAME) != 0 {
				w.mu.Lock()
				if !w.closed {
					w.unwatchLocked(path)
				}
				w.mu.Unlock()
			}
			if flags == 0 {
				continue
			}
			note := kqEvent(path, flags)
			if note.Op != 0 {
				w.emit(note)
			}
		}
	}
}

func (w *kqWatch) scanNew(dir string) {
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return
	}
	w.mu.Unlock()
	entries, err := os.ReadDir(dir)
	if err != nil {
		return
	}
	w.forgetMissingDirs(dir, entries)
	for _, entry := range entries {
		path := filepath.Join(dir, entry.Name())
		if entry.IsDir() {
			w.mu.Lock()
			_, seen := w.seen[path]
			if !seen {
				w.seen[path] = struct{}{}
			}
			closed := w.closed
			w.mu.Unlock()
			if !seen && !closed {
				w.emit(fsnotify.Event{Name: path, Op: fsnotify.Create})
			}
			continue
		}
		w.mu.Lock()
		_, known := w.fds[path]
		closed := w.closed
		w.mu.Unlock()
		if closed || known {
			continue
		}
		if err := w.watchOne(path, kqFileNotes, false); err != nil {
			continue
		}
		w.emit(fsnotify.Event{Name: path, Op: fsnotify.Create})
	}
}

func (w *kqWatch) forgetMissingDirs(dir string, entries []os.DirEntry) {
	present := make(map[string]struct{}, len(entries))
	for _, entry := range entries {
		if entry.IsDir() {
			present[filepath.Join(dir, entry.Name())] = struct{}{}
		}
	}
	prefix := dir + string(filepath.Separator)
	w.mu.Lock()
	defer w.mu.Unlock()
	for path := range w.seen {
		if len(path) <= len(prefix) || path[:len(prefix)] != prefix {
			continue
		}
		if _, ok := present[path]; ok {
			continue
		}
		rest := path[len(prefix):]
		if len(rest) == 0 || containsSlash(rest) {
			continue
		}
		delete(w.seen, path)
	}
}

func containsSlash(path string) bool {
	for i := 0; i < len(path); i++ {
		if path[i] == '/' || path[i] == '\\' {
			return true
		}
	}
	return false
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
