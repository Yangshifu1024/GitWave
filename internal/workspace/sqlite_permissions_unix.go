//go:build darwin || linux

package workspace

import (
	"fmt"
	"os"
)

func protectDatabaseFiles(path string) error {
	// An existing database may contain a proxy URL with embedded credentials.
	for _, suffix := range []string{"", "-wal", "-shm", "-journal"} {
		name := path + suffix
		// Closing a second descriptor can release SQLite's POSIX file locks.
		info, err := os.Stat(name)
		if suffix != "" && os.IsNotExist(err) {
			continue
		}
		if err != nil {
			return err
		}
		if !info.Mode().IsRegular() {
			return fmt.Errorf("%s must be a regular file", name)
		}
		if info.Mode().Perm() != 0o600 {
			if err := os.Chmod(name, 0o600); err != nil && !(suffix != "" && os.IsNotExist(err)) {
				return err
			}
		}
	}
	return nil
}
