//go:build !unix

package storage

import (
	"fmt"
	"os"
	"path/filepath"
)

type fileIdentity struct {
	canonicalPath string
	info          os.FileInfo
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
	resolved := path
	if followLinks {
		if eval, evalErr := filepath.EvalSymlinks(path); evalErr == nil {
			resolved = eval
		}
	}
	abs, err := filepath.Abs(resolved)
	if err == nil {
		resolved = abs
	}
	return fileIdentity{canonicalPath: resolved, info: info}, info, true, nil
}

func equalFileIdentity(a, b fileIdentity) bool {
	if a.info != nil && b.info != nil && os.SameFile(a.info, b.info) {
		return true
	}
	return a.canonicalPath != "" && a.canonicalPath == b.canonicalPath
}
