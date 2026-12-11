package gitcli

import "os"

func init() {
	// Host profiles may enable commit signing; keep in-package tests hermetic.
	_ = os.Setenv("GIT_CONFIG_GLOBAL", os.DevNull)
	_ = os.Setenv("GIT_CONFIG_SYSTEM", os.DevNull)
}
