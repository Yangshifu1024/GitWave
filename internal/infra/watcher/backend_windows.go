//go:build windows

package watcher

import (
	"encoding/binary"
	"errors"
	"path/filepath"
	"sync"
	"unicode/utf16"

	"github.com/fsnotify/fsnotify"
	"golang.org/x/sys/windows"
)

const winNotifyFilter = windows.FILE_NOTIFY_CHANGE_FILE_NAME |
	windows.FILE_NOTIFY_CHANGE_DIR_NAME |
	windows.FILE_NOTIFY_CHANGE_ATTRIBUTES |
	windows.FILE_NOTIFY_CHANGE_SIZE |
	windows.FILE_NOTIFY_CHANGE_LAST_WRITE

// winWatch is a non-recursive ReadDirectoryChanges backend. Close wakes readers
// through CancelIoEx and waits on their WaitGroup. The quit signal is not a
// reply token on the error channel, so error delivery cannot swallow it.
type winWatch struct {
	mu      sync.Mutex
	closed  bool
	quit    chan struct{}
	events  chan fsnotify.Event
	errors  chan error
	user    []string
	handles []windows.Handle
	readers sync.WaitGroup
}

func openBackend() (fsWatch, error) {
	return &winWatch{
		quit:   make(chan struct{}),
		events: make(chan fsnotify.Event, 256),
		errors: make(chan error, 16),
	}, nil
}

func (w *winWatch) Events() <-chan fsnotify.Event { return w.events }
func (w *winWatch) Errors() <-chan error          { return w.errors }

func (w *winWatch) WatchList() []string {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return nil
	}
	out := make([]string, len(w.user))
	copy(out, w.user)
	return out
}

func (w *winWatch) Add(name string) error {
	name = filepath.Clean(name)
	p, err := windows.UTF16PtrFromString(name)
	if err != nil {
		return err
	}
	h, err := windows.CreateFile(
		p,
		windows.FILE_LIST_DIRECTORY,
		windows.FILE_SHARE_READ|windows.FILE_SHARE_WRITE|windows.FILE_SHARE_DELETE,
		nil,
		windows.OPEN_EXISTING,
		windows.FILE_FLAG_BACKUP_SEMANTICS,
		0,
	)
	if err != nil {
		return err
	}
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		_ = windows.CloseHandle(h)
		return fsnotify.ErrClosed
	}
	w.handles = append(w.handles, h)
	w.user = append(w.user, name)
	w.readers.Add(1)
	w.mu.Unlock()
	go w.readDir(h, name)
	return nil
}

func (w *winWatch) Remove(name string) error {
	// Individual removal closes that directory handle. Readers exit on the
	// aborted read and Close still joins every reader that was started.
	name = filepath.Clean(name)
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.closed {
		return nil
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

func (w *winWatch) Close() error {
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return nil
	}
	w.closed = true
	handles := append([]windows.Handle(nil), w.handles...)
	close(w.quit)
	w.mu.Unlock()

	for _, h := range handles {
		_ = windows.CancelIoEx(h, nil)
	}
	w.readers.Wait()
	for _, h := range handles {
		_ = windows.CloseHandle(h)
	}
	close(w.events)
	close(w.errors)
	return nil
}

func (w *winWatch) readDir(h windows.Handle, dir string) {
	defer w.readers.Done()
	buf := make([]byte, 64*1024)
	for {
		select {
		case <-w.quit:
			return
		default:
		}
		var n uint32
		err := windows.ReadDirectoryChanges(h, &buf[0], uint32(len(buf)), false, winNotifyFilter, &n, nil, 0)
		select {
		case <-w.quit:
			return
		default:
		}
		if err != nil {
			if errors.Is(err, windows.ERROR_OPERATION_ABORTED) {
				return
			}
			w.emitError(err)
			return
		}
		if n == 0 {
			continue
		}
		w.parse(dir, buf[:n])
	}
}

func (w *winWatch) parse(dir string, buf []byte) {
	for len(buf) >= 12 {
		next := binary.LittleEndian.Uint32(buf[0:4])
		action := binary.LittleEndian.Uint32(buf[4:8])
		nlen := binary.LittleEndian.Uint32(buf[8:12])
		if int(nlen) < 0 || 12+int(nlen) > len(buf) {
			return
		}
		name := utf16Bytes(buf[12 : 12+nlen])
		full := dir
		if name != "" {
			full = filepath.Join(dir, name)
		}
		if op, ok := winOp(action); ok {
			w.emit(fsnotify.Event{Name: full, Op: op})
		}
		if next == 0 || int(next) > len(buf) {
			return
		}
		buf = buf[next:]
	}
}

func (w *winWatch) emit(ev fsnotify.Event) {
	select {
	case <-w.quit:
	case w.events <- ev:
	default:
	}
}

func (w *winWatch) emitError(err error) {
	if err == nil {
		return
	}
	select {
	case <-w.quit:
	case w.errors <- err:
	default:
	}
}

func winOp(action uint32) (fsnotify.Op, bool) {
	switch action {
	case windows.FILE_ACTION_ADDED, windows.FILE_ACTION_RENAMED_NEW_NAME:
		return fsnotify.Create, true
	case windows.FILE_ACTION_REMOVED:
		return fsnotify.Remove, true
	case windows.FILE_ACTION_MODIFIED:
		return fsnotify.Write, true
	case windows.FILE_ACTION_RENAMED_OLD_NAME:
		return fsnotify.Rename, true
	default:
		return 0, false
	}
}

func utf16Bytes(b []byte) string {
	if len(b)%2 == 1 {
		b = b[:len(b)-1]
	}
	u := make([]uint16, len(b)/2)
	for i := range u {
		u[i] = binary.LittleEndian.Uint16(b[i*2:])
	}
	return string(utf16.Decode(u))
}
