//go:build unix

package storage

import (
	"fmt"
	"os"
	"syscall"
)

type fileIdentity struct {
	dev uint64
	ino uint64
}

func getFileMetadata(path string, followLinks bool) (fileIdentity, os.FileInfo, bool, error) {
	var (
		info os.FileInfo
		err  error
	)
	if followLinks {
		info, err = os.Stat(path)
	} else {
		info, err = os.Lstat(path)
	}
	if err != nil {
		if os.IsNotExist(err) {
			return fileIdentity{}, nil, false, nil
		}
		return fileIdentity{}, nil, false, err
	}
	if !info.Mode().IsRegular() {
		return fileIdentity{}, nil, false, fmt.Errorf("%s must be a regular file", path)
	}
	st, ok := info.Sys().(*syscall.Stat_t)
	if !ok {
		return fileIdentity{}, nil, false, fmt.Errorf("unexpected stat type for %s", path)
	}
	return fileIdentity{dev: uint64(st.Dev), ino: uint64(st.Ino)}, info, true, nil
}

func equalFileIdentity(a, b fileIdentity) bool {
	return a == b
}
