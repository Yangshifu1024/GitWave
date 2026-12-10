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

// winDir is one non-recursive directory read. submitted is true only while an
// overlapped ReadDirectoryChanges is outstanding, and it is set under winWatch.mu.
type winDir struct {
	h         windows.Handle
	dir       string
	ov        windows.Overlapped
	buf       []byte
	submitted bool
	removed   bool
	done      chan struct{}
	released  chan struct{}
	closeOnce sync.Once
	ownerOnce sync.Once
}

// release cancels this directory's read and then closes its handle and event.
// One caller owns that work. Any other caller waits until the owner finishes.
func (d *winDir) release() {
	d.ownerOnce.Do(func() {
		defer close(d.released)
		h := d.h
		if h != 0 {
			_ = windows.CancelIoEx(h, &d.ov)
		}
		<-d.done
		d.closeHandle()
	})
	<-d.released
}

func (d *winDir) closeHandle() {
	d.closeOnce.Do(func() {
		if d.ov.HEvent != 0 {
			_ = windows.CloseHandle(d.ov.HEvent)
			d.ov.HEvent = 0
		}
		if d.h != 0 {
			_ = windows.CloseHandle(d.h)
			d.h = 0
		}
	})
}

// winWatch is a non-recursive ReadDirectoryChanges backend. Each read is
// overlapped. Close and the submit share one lock, so a reader cannot enter
// a read that Close will not cancel. Quit is not a reply token on the error channel.
type winWatch struct {
	mu         sync.Mutex
	closed     bool
	quit       chan struct{}
	events     chan fsnotify.Event
	errors     chan error
	dirs       []*winDir
	open       []*winDir
	readers    sync.WaitGroup
	beforeRead func()
	readCalls  int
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
	out := make([]string, 0, len(w.dirs))
	for _, dir := range w.dirs {
		if !dir.removed {
			out = append(out, dir.dir)
		}
	}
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
		windows.FILE_FLAG_BACKUP_SEMANTICS|windows.FILE_FLAG_OVERLAPPED,
		0,
	)
	if err != nil {
		return err
	}
	ev, err := windows.CreateEvent(nil, 1, 0, nil)
	if err != nil {
		_ = windows.CloseHandle(h)
		return err
	}
	dir := &winDir{
		h:        h,
		dir:      name,
		buf:      make([]byte, 64*1024),
		done:     make(chan struct{}),
		released: make(chan struct{}),
	}
	dir.ov.HEvent = ev
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		dir.closeHandle()
		return fsnotify.ErrClosed
	}
	w.dirs = append(w.dirs, dir)
	w.open = append(w.open, dir)
	w.readers.Add(1)
	w.mu.Unlock()
	go w.readDir(dir)
	return nil
}

func (w *winWatch) Remove(name string) error {
	name = filepath.Clean(name)
	w.mu.Lock()
	var dir *winDir
	kept := w.dirs[:0]
	for _, candidate := range w.dirs {
		if dir == nil && !candidate.removed && candidate.dir == name {
			candidate.removed = true
			dir = candidate
			continue
		}
		kept = append(kept, candidate)
	}
	w.dirs = kept
	w.mu.Unlock()
	if dir == nil {
		return nil
	}
	dir.release()
	w.dropOpen(dir)
	return nil
}

func (w *winWatch) dropOpen(dir *winDir) {
	w.mu.Lock()
	defer w.mu.Unlock()
	kept := w.open[:0]
	for _, candidate := range w.open {
		if candidate != dir {
			kept = append(kept, candidate)
		}
	}
	w.open = kept
}

func (w *winWatch) Close() error {
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return nil
	}
	w.closed = true
	// open still holds a directory Remove has detached until its handle is closed.
	dirs := append([]*winDir(nil), w.open...)
	close(w.quit)
	w.mu.Unlock()

	for _, dir := range dirs {
		dir.release()
	}
	w.readers.Wait()
	w.mu.Lock()
	w.open = nil
	w.mu.Unlock()
	close(w.events)
	close(w.errors)
	return nil
}

func (w *winWatch) readDir(dir *winDir) {
	defer w.readers.Done()
	defer close(dir.done)
	for {
		if w.beforeRead != nil {
			w.beforeRead()
		}
		w.mu.Lock()
		if w.closed || dir.removed {
			w.mu.Unlock()
			return
		}
		w.readCalls++
		var n uint32
		err := windows.ReadDirectoryChanges(dir.h, &dir.buf[0], uint32(len(dir.buf)), false, winNotifyFilter, &n, &dir.ov, 0)
		// A nil error means Windows accepted the OVERLAPPED read. The buffer
		// is not complete until GetOverlappedResult, and the OVERLAPPED must
		// not be reused before that.
		if err != nil && !errors.Is(err, windows.ERROR_IO_PENDING) {
			w.mu.Unlock()
			if !errors.Is(err, windows.ERROR_OPERATION_ABORTED) {
				w.emitError(err)
			}
			return
		}
		dir.submitted = true
		w.mu.Unlock()

		err = windows.GetOverlappedResult(dir.h, &dir.ov, &n, true)
		w.mu.Lock()
		dir.submitted = false
		stop := w.closed || dir.removed
		w.mu.Unlock()
		if stop || errors.Is(err, windows.ERROR_OPERATION_ABORTED) {
			return
		}
		if err != nil {
			w.emitError(err)
			return
		}
		if n > 0 {
			w.parse(dir.dir, dir.buf[:n])
		}
		_ = windows.ResetEvent(dir.ov.HEvent)
	}
}

func (w *winWatch) parse(dir string, buf []byte) {
	for len(buf) >= 12 {
		next := binary.LittleEndian.Uint32(buf[0:4])
		action := binary.LittleEndian.Uint32(buf[4:8])
		nlen := binary.LittleEndian.Uint32(buf[8:12])
		if 12+int(nlen) > len(buf) {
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
