//go:build !darwin && !linux && !windows

package workspace

func protectDatabaseFiles(string) error { return nil }
