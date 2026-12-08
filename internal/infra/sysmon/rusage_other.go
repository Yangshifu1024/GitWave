//go:build !unix && !windows

package sysmon

import "time"

func processCPUTime() (time.Duration, bool) {
	return 0, false
}
