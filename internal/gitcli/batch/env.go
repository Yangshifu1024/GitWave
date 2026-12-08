//go:build !plan9

package batch

import "os"

func execEnv() []string {
	return os.Environ()
}
