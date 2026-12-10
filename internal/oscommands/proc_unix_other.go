//go:build unix && !darwin && !linux

package oscommands

func childAlreadyExited(int) bool { return false }
