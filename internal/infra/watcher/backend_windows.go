//go:build windows

package watcher

import (
	"encoding/binary"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"strings"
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

// winDir owns one directory read and its handles.
type winDir struct {
	h         windows.Handle
	event     windows.Handle
	dir       string
	ov        windows.Overlapped
	buf       []byte
	recursive bool
	removed   bool
	done      chan struct{}
}

// winWatch shares one lock between submission and cancellation. Only the
// reader closes the handles of an installed directory, after its read ends.
type winWatch struct {
	mu         sync.Mutex
	closed     bool
	events     chan fsnotify.Event
	errors     chan error
	dirs       []*winDir
	readers    sync.WaitGroup
	beforeRead func()
	readCalls  int
}

func openBackend() (fsWatch, error) {
	return &winWatch{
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

func (w *winWatch) findDirLocked(name string) *winDir {
	for _, dir := range w.dirs {
		if !dir.removed && strings.EqualFold(dir.dir, name) {
			return dir
		}
	}
	return nil
}

func (w *winWatch) Add(name string) error { return w.add(name, false) }

func (w *winWatch) AddTree(name string) error { return w.add(name, true) }

func (w *winWatch) add(name string, recursive bool) error {
	name = filepath.Clean(name)
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return fsnotify.ErrClosed
	}
	found := w.findDirLocked(name)
	w.mu.Unlock()
	if found != nil {
		return nil
	}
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
	var info windows.ByHandleFileInformation
	err = windows.GetFileInformationByHandle(h, &info)
	if err == nil && info.FileAttributes&windows.FILE_ATTRIBUTE_DIRECTORY == 0 {
		err = windows.ERROR_DIRECTORY
	}
	if err != nil {
		_ = windows.CloseHandle(h)
		return err
	}
	event, err := windows.CreateEvent(nil, 1, 0, nil)
	if err != nil {
		_ = windows.CloseHandle(h)
		return err
	}
	dir := &winDir{
		h:     h,
		event: event,
		dir:   name, recursive: recursive,
		buf:  make([]byte, 64*1024),
		done: make(chan struct{}),
	}
	w.mu.Lock()
	if w.closed || w.findDirLocked(name) != nil {
		closed := w.closed
		w.mu.Unlock()
		_ = windows.CloseHandle(event)
		_ = windows.CloseHandle(h)
		if closed {
			return fsnotify.ErrClosed
		}
		return nil
	}
	w.dirs = append(w.dirs, dir)
	w.readers.Add(1)
	w.mu.Unlock()
	go w.readDir(dir)
	return nil
}

func (w *winWatch) Remove(name string) error {
	w.mu.Lock()
	dir := w.findDirLocked(filepath.Clean(name))
	if dir != nil {
		dir.removed = true
		_ = windows.CancelIoEx(dir.h, &dir.ov)
	}
	w.mu.Unlock()
	if dir != nil {
		<-dir.done
	}
	return nil
}

func (w *winWatch) Close() error {
	w.mu.Lock()
	if w.closed {
		w.mu.Unlock()
		return nil
	}
	w.closed = true
	for _, dir := range w.dirs {
		_ = windows.CancelIoEx(dir.h, &dir.ov)
	}
	w.mu.Unlock()

	w.readers.Wait()
	close(w.events)
	close(w.errors)
	return nil
}

func (w *winWatch) readDir(dir *winDir) {
	defer w.readers.Done()
	defer close(dir.done)
	lost := false
	defer func() {
		w.mu.Lock()
		_ = windows.CloseHandle(dir.event)
		_ = windows.CloseHandle(dir.h)
		w.dirs = slices.DeleteFunc(w.dirs, func(candidate *winDir) bool { return candidate == dir })
		notify := lost && !w.closed && !dir.removed
		w.mu.Unlock()
		// NTFS can recreate a deleted directory after the old handle is closed.
		if notify {
			w.emit(fsnotify.Event{Name: dir.dir, Op: fsnotify.Remove})
		}
	}()
	for {
		w.mu.Lock()
		beforeRead := w.beforeRead
		w.mu.Unlock()
		if beforeRead != nil {
			beforeRead()
		}
		n, err := w.readChanges(dir)
		w.mu.Lock()
		stop := w.closed || dir.removed
		w.mu.Unlock()
		if stop {
			return
		}
		if !w.handleRead(dir, n, err) {
			lost = true
			return
		}
	}
}

func (w *winWatch) handleRead(dir *winDir, n uint32, err error) bool {
	if errors.Is(err, windows.ERROR_NOTIFY_ENUM_DIR) || (err == nil && n == 0) {
		if current, statErr := os.Stat(dir.dir); statErr == nil && current.IsDir() {
			w.emitError(fsnotify.ErrEventOverflow)
			return true
		}
		return false
	}
	if err != nil {
		w.emitError(err)
		return false
	}
	w.parse(dir.dir, dir.buf[:n])
	return true
}

func (w *winWatch) readChanges(dir *winDir) (uint32, error) {
	w.mu.Lock()
	if w.closed || dir.removed {
		w.mu.Unlock()
		return 0, windows.ERROR_OPERATION_ABORTED
	}
	dir.ov = windows.Overlapped{HEvent: dir.event}
	if err := windows.ResetEvent(dir.event); err != nil {
		w.mu.Unlock()
		return 0, err
	}
	w.readCalls++
	var n uint32
	err := windows.ReadDirectoryChanges(dir.h, &dir.buf[0], uint32(len(dir.buf)), dir.recursive, winNotifyFilter, &n, &dir.ov, 0)
	w.mu.Unlock()

	// OVERLAPPED and the buffer remain owned by the kernel until completion,
	// including when ReadDirectoryChanges accepts the read synchronously.
	if err == nil || errors.Is(err, windows.ERROR_IO_PENDING) {
		err = windows.GetOverlappedResult(dir.h, &dir.ov, &n, true)
	}
	return n, err
}

func (w *winWatch) parse(dir string, buf []byte) {
	for len(buf) >= 12 {
		next := binary.LittleEndian.Uint32(buf[0:4])
		action := binary.LittleEndian.Uint32(buf[4:8])
		nlen := binary.LittleEndian.Uint32(buf[8:12])
		if nlen > uint32(len(buf)-12) {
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
		if next < 12+nlen || next > uint32(len(buf)) {
			return
		}
		buf = buf[next:]
	}
}

func (w *winWatch) emit(ev fsnotify.Event) {
	select {
	case w.events <- ev:
	default:
	}
}

func (w *winWatch) emitError(err error) {
	if err == nil {
		return
	}
	select {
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
