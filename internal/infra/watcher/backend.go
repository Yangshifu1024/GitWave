package watcher

import "github.com/fsnotify/fsnotify"

// fsWatch is a non-recursive directory watcher with a shutdown path that does
// not use fsnotify.Watcher.Close. That Close loses the Windows reply token when
// error delivery receives it, and on macOS it closes descriptors while the
// reader can still register new ones.
type fsWatch interface {
	Add(name string) error
	Remove(name string) error
	Close() error
	Events() <-chan fsnotify.Event
	Errors() <-chan error
	// WatchList returns nil after Close.
	WatchList() []string
}

const drainQueueLimit = 64

// treeWatch is provided by backends which can watch descendants with a single
// root handle. Keeping child directory handles open prevents subtree renames on NTFS.
type treeWatch interface{ AddTree(root string) error }
