//go:build !unix

package storage

// lockDownDBFiles is a no-op on non-Unix platforms (Windows uses default ACLs).
func lockDownDBFiles(_ string) {}
