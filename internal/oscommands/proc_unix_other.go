//go:build unix && !darwin && !linux

package oscommands

func directChildState(int) childState { return childUnknown }

func groupMemberPIDs(int) []int { return nil }

func lookupProcIdentity(int) (procToken, bool) { return procToken{}, false }
