//go:build linux

package oscommands

import (
	"bytes"
	"os"
	"strconv"
	"strings"
	"unsafe"
)

func groupMemberPIDs(pgid int) []int {
	entries, err := os.ReadDir("/proc")
	if err != nil {
		return nil
	}
	var out []int
	for _, entry := range entries {
		pid, err := strconv.Atoi(entry.Name())
		if err != nil || pid <= 0 {
			continue
		}
		id, ok := lookupProcIdentity(pid)
		if ok && id.pgid == pgid {
			out = append(out, pid)
		}
	}
	return out
}

func lookupProcIdentity(pid int) (procToken, bool) {
	raw, err := os.ReadFile("/proc/" + strconv.Itoa(pid) + "/stat")
	if err != nil {
		return procToken{}, false
	}
	end := bytes.LastIndexByte(raw, ')')
	if end < 0 || end+2 >= len(raw) {
		return procToken{}, false
	}
	fields := strings.Fields(string(raw[end+2:]))
	// After comm: state, ppid, pgrp, ..., starttime is field 20.
	if len(fields) < 20 {
		return procToken{}, false
	}
	pgrp, err := strconv.Atoi(fields[2])
	if err != nil {
		return procToken{}, false
	}
	start, err := strconv.ParseUint(fields[19], 10, 64)
	if err != nil {
		return procToken{}, false
	}
	return procToken{pid: pid, pgid: pgrp, start: start}, true
}

func directChildState(pid int) childState {
	// On 64-bit Linux the siginfo union is padded, so si_pid starts at 16.
	// On 32-bit it starts at 12. WNOWAIT is 0x1000000.
	pidAt := 12
	if unsafe.Sizeof(uintptr(0)) == 8 {
		pidAt = 16
	}
	return waitidState(pid, 0x1000000, pidAt)
}
