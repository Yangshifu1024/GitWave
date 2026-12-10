//go:build unix && !darwin && !linux

package oscommands

func directChildState(int) childState { return childRunning }
