//go:build linux

package watcher

import (
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"unsafe"

	"github.com/fsnotify/fsnotify"
	"golang.org/x/sys/unix"
)

const inotifyMask = unix.IN_MODIFY | unix.IN_CREATE | unix.IN_DELETE | unix.IN_DELETE_SELF |
	unix.IN_MOVE | unix.IN_MOVE_SELF | unix.IN_ATTRIB | unix.IN_CLOSE_WRITE

// inoWatch is a non-recursive inotify backend. Close marks the watcher stopped
// before the read fd is closed, and the reader does not add watches after that.
type inoWatch struct {
	mu         sync.Mutex
	closed     bool
	fd         int
	wake       [2]int
	byWD       map[int]string
	user       []string
	events     chan fsnotify.Event
	errors     chan error
	readerDone chan struct{}
	waiting    chan struct{}
	waitOnce   sync.Once
}

func openBackend() (fsWatch, error) {
	// IN_NONBLOCK and IN_CLOEXEC are O_NONBLOCK and O_CLOEXEC. One call sets both.
	fd, err := unix.InotifyInit1(unix.O_NONBLOCK | unix.O_CLOEXEC)
	if err != nil {
		return nil, err
	}
	var wake [2]int
	if err := unix.Pipe2(wake[:], unix.O_NONBLOCK|unix.O_CLOEXEC); err != nil {
		_ = unix.Close(fd)
		return nil, err
	}
	w := &inoWatch{
		fd:         fd,
		wake:       wake,
		byWD:       make(map[int]string),
		events:     make(chan fsnotify.Event, 256),
		errors:     make(chan error, 16),
		readerDone: make(chan struct{}),
		waiting:    make(chan struct{}),
	}
	go w.read()
	return w, nil
}

func (w *inoWatch) Events() <-chan fsnotify.Event { return w.events }
func (w *inoWatch) Errors() <-chan error          { return w.errors }

func (w *inoWatch) WatchList() []string {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return nil
	}
	out := make([]string, len(w.user))
	copy(out, w.user)
	return out
}

func (w *inoWatch) Add(name string) error {
	name = filepath.Clean(name)
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return fsnotify.ErrClosed
	}
	if slices.Contains(w.user, name) {
		return nil
	}
	wd, err := unix.InotifyAddWatch(w.fd, name, inotifyMask)
	if err != nil {
		return err
	}
	if _, exists := w.byWD[wd]; exists {
		return nil // inotify can return the same descriptor for path aliases
	}
	w.byWD[wd] = name
	w.user = append(w.user, name)
	return nil
}

func (w *inoWatch) Remove(name string) error {
	name = filepath.Clean(name)
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return nil
	}
	for wd, path := range w.byWD {
		if path == name {
			_, _ = unix.InotifyRmWatch(w.fd, uint32(wd))
			w.forgetLocked(wd, path)
		}
	}
	return nil
}

func (w *inoWatch) forgetLocked(wd int, path string) {
	delete(w.byWD, wd)
	w.user = slices.DeleteFunc(w.user, func(name string) bool { return name == path })
}

func (w *inoWatch) Close() error {
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return nil
	}
	w.closed = true
	w.mu.Unlock()
	// Closing a blocking inotify fd does not wake Read. The wake pipe does.
	_, _ = unix.Write(w.wake[1], []byte{1})
	<-w.readerDone
	// The reader has left poll. Closing the fd now releases the instance and its watches.
	_ = unix.Close(w.fd)
	_ = unix.Close(w.wake[0])
	_ = unix.Close(w.wake[1])
	close(w.events)
	close(w.errors)
	return nil
}

func (w *inoWatch) read() {
	defer close(w.readerDone)
	buf := make([]byte, 4096)
	for {
		w.waitOnce.Do(func() { close(w.waiting) })
		fds := []unix.PollFd{
			{Fd: int32(w.fd), Events: unix.POLLIN},
			{Fd: int32(w.wake[0]), Events: unix.POLLIN},
		}
		_, err := unix.Poll(fds, -1)
		if err == unix.EINTR {
			continue
		}
		if err != nil {
			w.emitError(err)
			return
		}
		if fds[1].Revents != 0 {
			return
		}
		if fds[0].Revents&(unix.POLLIN|unix.POLLERR|unix.POLLHUP) == 0 {
			continue
		}
		for {
			n, err := unix.Read(w.fd, buf)
			if err == unix.EAGAIN || err == unix.EWOULDBLOCK {
				break
			}
			if err != nil {
				if err == unix.EINTR {
					continue
				}
				w.mu.Lock()
				closed := w.closed
				w.mu.Unlock()
				if !closed {
					w.emitError(err)
				}
				return
			}
			if n == 0 {
				break
			}
			w.mu.Lock()
			if w.closed {
				w.mu.Unlock()
				return
			}
			w.parse(buf[:n])
			w.mu.Unlock()
		}
	}
}

func (w *inoWatch) parse(buf []byte) {
	sizeof := int(unsafe.Sizeof(unix.InotifyEvent{}))
	for offset := 0; offset+sizeof <= len(buf); {
		raw := (*unix.InotifyEvent)(unsafe.Pointer(&buf[offset]))
		nameLen := int(raw.Len)
		next := offset + sizeof + nameLen
		if next > len(buf) {
			return
		}
		if raw.Mask&unix.IN_Q_OVERFLOW != 0 {
			w.emitError(fsnotify.ErrEventOverflow)
			offset = next
			continue
		}
		wd := int(raw.Wd)
		dir := w.byWD[wd]
		var name string
		if nameLen > 0 {
			name = strings.TrimRight(string(buf[offset+sizeof:next]), "\x00")
		}
		if raw.Mask&unix.IN_IGNORED != 0 {
			w.forgetLocked(wd, dir)
		} else if raw.Mask&unix.IN_MOVE_SELF != 0 && dir != "" {
			_, _ = unix.InotifyRmWatch(w.fd, uint32(wd))
			w.forgetLocked(wd, dir)
		}
		path := dir
		if name != "" && dir != "" {
			path = filepath.Join(dir, name)
		}
		if path != "" {
			if ev, ok := inoEvent(path, raw.Mask); ok {
				w.emitLocked(ev)
			}
		}
		offset = next
	}
}

func (w *inoWatch) emitLocked(ev fsnotify.Event) {
	select {
	case w.events <- ev:
	default:
	}
}

func (w *inoWatch) emitError(err error) {
	if err == nil {
		return
	}
	select {
	case w.errors <- err:
	default:
	}
}

func inoEvent(path string, mask uint32) (fsnotify.Event, bool) {
	var op fsnotify.Op
	if mask&(unix.IN_CREATE|unix.IN_MOVED_TO) != 0 {
		op |= fsnotify.Create
	}
	if mask&(unix.IN_DELETE|unix.IN_DELETE_SELF|unix.IN_MOVED_FROM) != 0 {
		op |= fsnotify.Remove
	}
	if mask&(unix.IN_MODIFY|unix.IN_CLOSE_WRITE) != 0 {
		op |= fsnotify.Write
	}
	if mask&unix.IN_ATTRIB != 0 {
		op |= fsnotify.Chmod
	}
	if mask&unix.IN_MOVE_SELF != 0 {
		op |= fsnotify.Rename
	}
	if op == 0 {
		return fsnotify.Event{}, false
	}
	return fsnotify.Event{Name: path, Op: op}, true
}
